//! Keep the original receiver alive until its release buffers have come back.

use std::time::{Duration, Instant};

use anyhow::Result;
use api::{GraphLinkId, PortId as ApiPortId};
use client::{ClientNodeId, Direction, MixId, Port, PortId, Stream};

use crate::audio::control;
use crate::mixer::{PortIndex, Processor};

use super::bridge::{Bridge, PortMapping};

const MIDI_RETIREMENT_TIMEOUT: Duration = Duration::from_secs(2);

pub(super) struct Retirement {
    pub(super) id: ApiPortId,
    pub(super) mapping: PortMapping,
    receivers: Vec<Receiver>,
    links: Vec<GraphLinkId>,
    until: Instant,
}

/// One port that carried a retiring output, and who was reading it then.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Receiver {
    node: ClientNodeId,
    port: PortId,
    revision: u64,
    mixes: Vec<MixId>,
}

impl Receiver {
    fn of(node: ClientNodeId, port: &Port) -> Self {
        Self {
            node,
            port: port.id,
            revision: port.receiver_revision(),
            mixes: port.mixes().map(|mix| mix.id()).collect(),
        }
    }

    fn matches(&self, revision: u64, mixes: impl Iterator<Item = MixId>) -> bool {
        self.revision == revision && self.mixes.iter().copied().eq(mixes)
    }

    fn port<'a>(&self, stream: &'a Stream) -> Option<&'a Port> {
        stream
            .node(self.node)
            .ok()?
            .ports
            .get(Direction::Output, self.port)
            .ok()
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Progress {
    Waiting,
    Complete,
    ReceiversChanged,
    Expired,
}

impl Retirement {
    pub(super) fn owns(&self, index: PortIndex) -> bool {
        self.mapping
            .channels
            .iter()
            .any(|port| port.index() == index.index())
    }

    /// Whether every port it was carried on still has the receivers it had.
    fn unchanged(&self, stream: &Stream) -> bool {
        self.receivers.iter().all(|receiver| {
            receiver.port(stream).is_some_and(|port| {
                receiver.matches(port.receiver_revision(), port.mixes().map(|mix| mix.id()))
            })
        })
    }

    /// Whether any receiver still holds a buffer it was handed.
    fn outstanding(&self, stream: &Stream) -> bool {
        self.receivers
            .iter()
            .any(|receiver| receiver.port(stream).is_some_and(outstanding))
    }

    /// Whether the release batch may go out through one port of the output.
    pub(super) fn can_publish(&self, node: ClientNodeId, port: &Port) -> bool {
        self.publishable(
            (node, port.id),
            port.receiver_revision(),
            port.mixes().map(|mix| mix.id()),
            outstanding(port),
        )
    }

    fn publishable(
        &self,
        at: (ClientNodeId, PortId),
        revision: u64,
        mixes: impl Iterator<Item = MixId>,
        pending: bool,
    ) -> bool {
        !pending
            && self
                .receivers
                .iter()
                .find(|receiver| (receiver.node, receiver.port) == at)
                .is_some_and(|receiver| receiver.matches(revision, mixes))
    }

    fn progress(
        &self,
        now: Instant,
        pending: bool,
        unchanged: bool,
        outstanding: bool,
    ) -> Progress {
        if !unchanged {
            Progress::ReceiversChanged
        } else if !pending && !outstanding {
            Progress::Complete
        } else if now >= self.until {
            Progress::Expired
        } else {
            Progress::Waiting
        }
    }
}

fn outstanding(port: &Port) -> bool {
    // Both slots matter: the last release can still belong to the previous
    // async cycle. A free buffer elsewhere in the pool is not acknowledgement.
    port.output_pending()
}

fn detach_audio(mixer: &mut Processor, mapping: &PortMapping) {
    for local in mapping.channels.iter().take(mapping.audio_channels) {
        mixer
            .output_channels
            .remove(PortIndex::new(local.index() as u32));
    }
    if let Some(output) = mixer.outputs.get_mut(mapping.slot) {
        for channel in output.channels.iter_mut().take(mapping.audio_channels) {
            channel.active = false;
            channel.format = None;
            channel.buffer.fill(0.0);
        }
    }
}

impl Bridge {
    pub(super) fn begin_output_retirement(
        &mut self,
        mixer: &mut Processor,
        id: ApiPortId,
        mapping: &PortMapping,
        stream: &mut Stream,
        now: Instant,
    ) -> Result<bool> {
        let Some(local) = mapping.channels.get(mapping.audio_channels).copied() else {
            return Ok(false);
        };

        let receivers = self
            .endpoints
            .of(Direction::Output, PortIndex::new(local.index() as u32))
            .iter()
            .filter_map(|&(node, port)| {
                let port = stream
                    .node(node)
                    .ok()?
                    .ports
                    .get(Direction::Output, port)
                    .ok()?;
                Some(Receiver::of(node, port))
            })
            .filter(|receiver| !receiver.mixes.is_empty())
            .collect::<Vec<_>>();

        if receivers.is_empty() {
            return Ok(false);
        }

        let retirement = Retirement {
            id,
            mapping: PortMapping {
                channels: vec![local],
                audio_channels: 0,
                device: None,
                ..mapping.clone()
            },
            receivers,
            links: self
                .graph
                .desired
                .iter()
                .filter(|(_, link)| {
                    link.port == id && link.target.channel() == Some(mapping.audio_channels as u32)
                })
                .map(|(id, _)| *id)
                .collect(),
            until: now + MIDI_RETIREMENT_TIMEOUT,
        };
        detach_audio(mixer, mapping);
        for local in mapping.channels.iter().take(mapping.audio_channels) {
            self.release_channel(Direction::Output, *local, stream)?;
        }
        if let Some(device) = mapping.device {
            self.drop_device(device, stream)?;
        }
        self.start_retirement(mixer, retirement);
        Ok(true)
    }

    fn start_retirement(&mut self, mixer: &mut Processor, retirement: Retirement) {
        self.feeds_dirty = true;
        for link in &retirement.links {
            self.graph.desired.remove(link);
        }
        control::retire_output(mixer, retirement.mapping.slot);
        self.retiring.push(retirement);
    }

    pub(super) fn retiring_link(&self, id: GraphLinkId) -> bool {
        self.retiring
            .iter()
            .any(|retirement| retirement.links.contains(&id))
    }

    pub(super) fn take_removed_graph_link(
        &mut self,
        id: GraphLinkId,
    ) -> Option<std::collections::HashMap<super::graph::WireKey, super::graph::LiveLink>> {
        self.graph.desired.remove(&id);
        self.feeds_dirty = true;
        self.graph.dirty = true;
        if self.retiring_link(id) {
            None
        } else {
            self.graph.created.remove(&id)
        }
    }

    pub(super) fn retirement_timeout(&self, now: Instant) -> Option<i32> {
        self.retiring
            .iter()
            .map(|retirement| {
                let left = retirement.until.saturating_duration_since(now);
                i32::try_from(left.as_millis()).unwrap_or(i32::MAX).max(1)
            })
            .min()
    }

    pub(super) fn advance_retirements(
        &mut self,
        mixer: &mut Processor,
        stream: &mut Stream,
        now: Instant,
    ) -> Result<()> {
        let mut index = 0;
        while let Some(retirement) = self.retiring.get(index) {
            let progress = retirement.progress(
                now,
                mixer.output_release_pending(retirement.mapping.slot, retirement.id),
                retirement.unchanged(stream),
                retirement.outstanding(stream),
            );
            if progress == Progress::Waiting {
                index += 1;
                continue;
            }
            let retirement = self.retiring.remove(index);
            if progress != Progress::Complete {
                tracing::warn!(port = ?retirement.id, ?progress,
                    "MIDI output retirement cancelled; releases may remain unacknowledged");
            }
            for link in retirement.links {
                if let Some(links) = self.graph.created.remove(&link) {
                    for live in links.into_values() {
                        self.graph.by_object.remove(&live.object);
                        stream.destroy_graph_link(live.object)?;
                    }
                }
            }
            self.endpoints_dirty = true;
            self.graph.dirty = true;
            self.finish_output_retirement(mixer, retirement.id, retirement.mapping, stream)?;
        }
        Ok(())
    }

    fn finish_output_retirement(
        &mut self,
        mixer: &mut Processor,
        id: ApiPortId,
        mapping: PortMapping,
        stream: &mut Stream,
    ) -> Result<()> {
        for local in &mapping.channels {
            self.drop_channel_ports(Direction::Output, *local, stream)?;
        }
        if let Some(device) = mapping.device {
            self.drop_device(device, stream)?;
        }
        self.release_retired_output(mixer, id, &mapping);
        Ok(())
    }

    fn release_retired_output(
        &mut self,
        mixer: &mut Processor,
        id: ApiPortId,
        mapping: &PortMapping,
    ) {
        mixer.midi_pending.retain(|(_, port, _)| *port != id);
        for local in &mapping.channels {
            self.output_ids.release(local.index());
        }
        if !mixer
            .outputs
            .get(mapping.slot)
            .is_some_and(|output| output.id == id)
        {
            return;
        }
        for local in &mapping.channels {
            mixer
                .output_channels
                .remove(PortIndex::new(local.index() as u32));
        }
        control::remove_port(mixer, mapping.slot, api::Direction::Output);
        self.output_slots.release(mapping.slot);
    }

    pub(super) fn warn_retirements_on_shutdown(&self) {
        for retirement in &self.retiring {
            tracing::warn!(port = ?retirement.id,
                "Shutdown cancelled MIDI output retirement; releases may remain unacknowledged");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::mixer::testing::{Availability, Rig};

    const NODE: ClientNodeId = ClientNodeId::new(3);

    /// The one port a test's output was carried on, read by one receiver.
    fn receiver(port: u32) -> Receiver {
        Receiver {
            node: NODE,
            port: PortId::new(port),
            revision: 1,
            mixes: vec![MixId::new(1)],
        }
    }

    fn begin(bridge: &mut Bridge, rig: &mut Rig, now: Instant) {
        let id = rig.mixer.outputs[0].id;
        let link = GraphLinkId::new(10);
        let external = client::GlobalId::new(99);
        let object = client::GraphLinkObjectId::new(20);
        bridge.graph.desired.insert(
            link,
            super::super::graph::DesiredLink {
                port: id,
                target: api::LinkTarget::Port { channel: 0 },
                direction: api::Direction::Output,
                rule: api::Rule::always(),
                enabled: true,
                exclusive: false,
            },
        );
        bridge.graph.created.insert(
            link,
            [(
                (0, external),
                super::super::graph::LiveLink {
                    object,
                    global: Some(client::GlobalId::new(88)),
                    own: client::GlobalId::new(89),
                    peer: client::GlobalId::new(90),
                    state: None,
                    since: None,
                    broken: false,
                },
            )]
            .into_iter()
            .collect(),
        );
        bridge.graph.by_object.insert(object, (link, (0, external)));
        let mapping = PortMapping {
            direction: Direction::Output,
            channels: vec![PortId::new(0)],
            audio_channels: 0,
            device: None,
            slot: 0,
        };
        bridge.output_slots.next = 2;
        bridge.start_retirement(
            &mut rig.mixer,
            Retirement {
                id,
                mapping,
                receivers: vec![receiver(0)],
                links: vec![link],
                until: now + MIDI_RETIREMENT_TIMEOUT,
            },
        );
    }

    fn progress(
        bridge: &Bridge,
        rig: &Rig,
        now: Instant,
        unchanged: bool,
        outstanding: bool,
    ) -> Progress {
        let retirement = &bridge.retiring[0];
        retirement.progress(
            now,
            rig.mixer.output_release_pending(0, retirement.id),
            unchanged,
            outstanding,
        )
    }

    #[test]
    fn retiring_outputs_drain_actual_cycles_before_ack_and_never_feed_new_destinations() {
        for bus in [false, true] {
            let builder = Rig::builder()
                .duration(64)
                .midi_input()
                .midi_input()
                .midi_bus()
                .midi_output()
                .midi_output()
                .direct(1, 1);
            let mut rig = if bus {
                builder.route(0, 0).send(0, 0).build()
            } else {
                builder.direct(0, 0).build()
            };
            let mut bridge = Bridge::new(Arc::new(crate::network::Engine::default()), None);
            let chord: Vec<_> = (0..128).map(|note| [0x90, note, 100]).collect();
            let events: Vec<_> = chord.iter().map(|note| (31, note.as_slice())).collect();
            rig.feed_midi(0, &events);
            rig.cycle().expect("chord starts");
            assert_eq!(rig.published_midi(0).len(), 128);
            rig.transport.set_event_capacity(0, 7);
            rig.feed_midi(0, &vec![(0, &[0xf8][..]); 300]);
            rig.cycle().expect("older carried traffic");
            assert_eq!(rig.published_midi(0).len(), 7);
            let published = rig.publishes_on(0);
            let now = Instant::now();
            begin(&mut bridge, &mut rig, now);
            assert_eq!(bridge.output_slots.alloc(), 2, "old slot stays reserved");

            // An outstanding handover or a temporarily inactive receiver cannot
            // consume the pending releases. The other output remains live.
            rig.transport.set_availability(0, Availability::Busy);
            rig.feed_midi(0, &[(0, &[0x90, 72, 100])]);
            rig.feed_midi(1, &[(0, &[0x91, 60, 100])]);
            rig.cycle().expect("receiver still owns previous handover");
            assert_eq!(rig.publishes_on(0), published);
            assert_eq!(rig.published_midi(1), [(0, vec![0x91, 60, 100])]);
            assert_eq!(progress(&bridge, &rig, now, true, true), Progress::Waiting);
            rig.feed_midi(1, &[]);
            rig.transport
                .set_availability(0, Availability::Unnegotiated);
            rig.cycle().expect("receiver temporarily inactive");
            assert_eq!(progress(&bridge, &rig, now, true, false), Progress::Waiting);
            rig.transport.set_availability(0, Availability::Ready);
            let mut releases = Vec::new();
            let mut clocks = 7;
            for cycle in 0..100 {
                rig.cycle().expect("release-only cycle");
                for (_, message) in rig.published_midi(0) {
                    if message == &[0xf8] {
                        clocks += 1;
                    } else {
                        releases.push(message.clone());
                    }
                }
                assert!(rig.published_midi(1).is_empty());
                let at = now + Duration::from_millis(cycle);
                assert_eq!(
                    progress(&bridge, &rig, at, true, true),
                    Progress::Waiting,
                    "admission alone cannot finish retirement"
                );
                if progress(&bridge, &rig, at, true, false) == Progress::Complete {
                    break;
                }
            }
            assert_eq!(clocks, 300);
            assert_eq!(
                releases,
                (0..128).map(|note| vec![0x80, note, 0]).collect::<Vec<_>>()
            );
            assert_eq!(
                progress(&bridge, &rig, now, true, false),
                Progress::Complete
            );
            let retired = bridge.retiring.remove(0);
            bridge.release_retired_output(&mut rig.mixer, retired.id, &retired.mapping);
            assert_eq!(bridge.output_slots.alloc(), 0);
            rig.reseat_output(0, ApiPortId::new(999), Some(crate::mixer::Format::Midi));
            rig.mixer.output_channels.insert(PortIndex::new(0), 0, 0);
            rig.feed_midi(0, &[]);
            assert!(rig.mixer.tell(ApiPortId::new(999), &[0x92, 64, 100]));
            rig.cycle().expect("replacement owes no old release");
            assert_eq!(rig.published_midi(0), [(0, vec![0x92, 64, 100])]);
            assert!(rig.mixer.midi_pending.is_empty());
        }
    }

    #[test]
    fn empty_debt_still_waits_for_handover_and_expires_without_cycles() {
        let mut rig = Rig::builder().midi_output().midi_output().build();
        let mut bridge = Bridge::new(Arc::new(crate::network::Engine::default()), None);
        let now = Instant::now();
        begin(&mut bridge, &mut rig, now);
        assert!(!rig.mixer.output_release_pending(0, rig.mixer.outputs[0].id));
        assert_eq!(progress(&bridge, &rig, now, true, true), Progress::Waiting);
        assert_eq!(bridge.retirement_timeout(now), Some(2000));
        assert_eq!(
            progress(&bridge, &rig, now + MIDI_RETIREMENT_TIMEOUT, true, true),
            Progress::Expired
        );
        assert_eq!(
            progress(&bridge, &rig, now, true, false),
            Progress::Complete
        );
        assert_eq!(
            progress(&bridge, &rig, now, false, false),
            Progress::ReceiversChanged
        );
    }

    #[test]
    fn retirement_keeps_old_links_but_never_rematches_or_admits_another_receiver() {
        let mut rig = Rig::builder().midi_output().midi_output().build();
        let mut bridge = Bridge::new(Arc::new(crate::network::Engine::default()), None);
        begin(&mut bridge, &mut rig, Instant::now());
        let link = GraphLinkId::new(10);
        assert!(
            !bridge.graph.desired.contains_key(&link),
            "no rule remains to match new peers"
        );
        assert!(bridge.graph.created.contains_key(&link));
        assert!(
            bridge.take_removed_graph_link(link).is_none(),
            "GraphLinkRemoved keeps the old wire"
        );
        assert!(bridge.graph.created.contains_key(&link));
        assert!(
            bridge
                .graph
                .by_object
                .contains_key(&client::GraphLinkObjectId::new(20))
        );
        assert!(
            bridge.feeds_dirty,
            "ordinary network taps are still reconciled immediately"
        );

        let retirement = &bridge.retiring[0];
        let at = (NODE, PortId::new(0));
        assert!(retirement.publishable(at, 1, [MixId::new(1)].into_iter(), false));
        assert!(!retirement.publishable(at, 1, [MixId::new(1)].into_iter(), true));
        assert!(
            !retirement.publishable(at, 2, [MixId::new(1)].into_iter(), false),
            "same mix id with a new IO region is a different receiver"
        );
        assert!(!retirement.publishable(at, 1, [MixId::new(2)].into_iter(), false));
        assert!(!retirement.publishable(at, 1, [MixId::new(1), MixId::new(2)].into_iter(), false));
        assert!(!retirement.publishable(
            (NODE, PortId::new(1)),
            1,
            [MixId::new(1)].into_iter(),
            false
        ));
        assert!(
            !retirement.publishable(
                (ClientNodeId::new(4), PortId::new(0)),
                1,
                [MixId::new(1)].into_iter(),
                false
            ),
            "a port of another stream is not one it was carried on"
        );

        bridge.retiring.clear();
        assert!(
            bridge.take_removed_graph_link(link).is_some(),
            "final removal can take the old wire"
        );
        assert!(!bridge.graph.created.contains_key(&link));
    }

    #[test]
    fn receiver_replacement_cancels_release_debt_without_touching_the_new_output() {
        let mut rig = Rig::builder()
            .midi_input()
            .midi_output()
            .midi_output()
            .direct(0, 0)
            .build();
        let mut bridge = Bridge::new(Arc::new(crate::network::Engine::default()), None);
        rig.feed_midi(0, &[(0, &[0x90, 60, 100])]);
        rig.cycle().expect("held note");
        let now = Instant::now();
        begin(&mut bridge, &mut rig, now);
        assert_eq!(
            progress(&bridge, &rig, now, false, false),
            Progress::ReceiversChanged
        );
        let retired = bridge.retiring.remove(0);
        let new = ApiPortId::new(999);
        rig.mixer.outputs[0].clear();
        rig.reseat_output(0, new, Some(crate::mixer::Format::Midi));
        bridge.release_retired_output(&mut rig.mixer, retired.id, &retired.mapping);
        assert_eq!(rig.mixer.outputs[0].id, new);
        rig.feed_midi(0, &[]);
        assert!(rig.mixer.tell(new, &[0x92, 64, 100]));
        rig.cycle().expect("new receiver gets no old debt");
        assert_eq!(rig.published_midi(0), [(0, vec![0x92, 64, 100])]);
        assert!(rig.mixer.midi_pending.is_empty());
    }

    #[test]
    fn an_unsendable_release_remains_pending_until_the_explicit_deadline() {
        let mut rig = Rig::builder()
            .midi_input()
            .midi_output()
            .midi_output()
            .direct(0, 0)
            .build();
        let mut bridge = Bridge::new(Arc::new(crate::network::Engine::default()), None);
        rig.feed_midi(0, &[(0, &[0x90, 60, 100])]);
        rig.cycle().expect("held note");
        let now = Instant::now();
        begin(&mut bridge, &mut rig, now);
        rig.transport.set_event_bytes(0, 2);
        rig.feed_midi(0, &[]);
        rig.cycle()
            .expect("release cannot fit in negotiated buffer");
        assert!(rig.published_midi(0).is_empty());
        assert_eq!(progress(&bridge, &rig, now, true, false), Progress::Waiting);
        assert_eq!(
            progress(&bridge, &rig, now + MIDI_RETIREMENT_TIMEOUT, true, false),
            Progress::Expired
        );
        assert_eq!(rig.mixer.window.output_events_dropped, 0);
    }

    #[test]
    fn mixed_output_removal_detaches_audio_before_its_midi_release_cycle() {
        let mut rig = Rig::builder()
            .duration(64)
            .mixed_input(api::Kind::Stereo)
            .mixed_output(api::Kind::Stereo)
            .direct(0, 0)
            .build();
        rig.feed(0, &vec![0.5; 64]);
        rig.feed_midi(0, &[(0, &[0x90, 60, 100])]);
        rig.cycle().expect("mixed signal");
        assert!(rig.published(0, 0).iter().any(|sample| *sample != 0.0));
        let published = rig.publishes_on(0);
        let mut bridge = Bridge::new(Arc::new(crate::network::Engine::default()), None);
        let mapping = PortMapping {
            direction: Direction::Output,
            channels: vec![PortId::new(0), PortId::new(1), PortId::new(2)],
            audio_channels: 2,
            device: None,
            slot: 0,
        };
        detach_audio(&mut rig.mixer, &mapping);
        assert!(rig.mixer.output_channels.get(PortIndex::new(0)).is_none());
        assert!(rig.mixer.output_channels.get(PortIndex::new(1)).is_none());
        assert!(rig.mixer.output_channels.get(PortIndex::new(2)).is_some());
        let now = Instant::now();
        let id = rig.mixer.outputs[0].id;
        bridge.start_retirement(
            &mut rig.mixer,
            Retirement {
                id,
                mapping: PortMapping {
                    channels: vec![PortId::new(2)],
                    audio_channels: 0,
                    ..mapping
                },
                receivers: vec![receiver(2)],
                links: Vec::new(),
                until: now + MIDI_RETIREMENT_TIMEOUT,
            },
        );
        rig.set_solo(crate::mixer::testing::Target::Input(0), 1.0, true);
        rig.feed_midi(0, &[(0, &[0x90, 72, 100])]);
        rig.cycle()
            .expect("only old note release remains deliverable");
        assert_eq!(
            rig.publishes_on(0),
            published,
            "removed audio endpoints cannot publish again"
        );
        assert!(
            rig.mixer.outputs[0]
                .channels
                .iter()
                .take(2)
                .all(|channel| channel.buffer.iter().all(|sample| *sample == 0.0))
        );
        assert_eq!(rig.published_midi(0), [(0, vec![0x80, 60, 0])]);
        assert_eq!(progress(&bridge, &rig, now, true, true), Progress::Waiting);
        assert_eq!(
            progress(&bridge, &rig, now, true, false),
            Progress::Complete
        );
    }
}
