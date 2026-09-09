//! What this machine offers a peer.

use std::collections::HashMap;

use api::{Direction, PortId};
use peer::StreamId;

use crate::network::{Engine, LinkId, Offered, Stream};
use crate::shared::SharedState;

/// One offer, as this end holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Made {
    pub(super) port: PortId,
    pub(super) midi: bool,
    pub(super) rate: u32,
    pub(super) frames: u32,
    pub(super) stream: StreamId,
    pub(super) name: String,
    pub(super) accepts: bool,
}

/// One of this desk's ports, on the way to being an offer.
struct Wanted {
    order: u32,
    port: PortId,
    direction: Direction,
    name: String,
    midi: bool,
    rate: u32,
    frames: u32,
}

/// What one link is being offered, and the numbering it was offered under.
pub(super) struct Offering {
    link: LinkId,
    streams: HashMap<(PortId, bool), StreamId>,
    next: u32,
    last: Option<Vec<Made>>,
}

impl Offering {
    pub(super) fn new(link: LinkId) -> Self {
        Self {
            link,
            streams: HashMap::new(),
            next: 1,
            last: None,
        }
    }

    /// What to offer now, or `None` where it is what was offered last.
    pub(super) fn restate(&mut self, shared: &SharedState<'_>, engine: &Engine) -> Option<&[Made]> {
        let made = self.made(shared);

        if self.last.as_deref() == Some(&made[..]) {
            return None;
        }

        let mut keys = Vec::with_capacity(made.len());

        for offer in &made {
            let key = Stream {
                link: self.link,
                offered: Offered::Here,
                stream: offer.stream,
            };

            engine.open_own(key, offer.port, offer.accepts, offer.frames);
            keys.push(key);
        }

        engine.withdraw_own(self.link, &keys);

        Some(self.last.insert(made))
    }

    /// This desk's ports, as offers.
    fn made(&mut self, shared: &SharedState<'_>) -> Vec<Made> {
        let ports = shared.ports().lock();

        let (rate, frames) = shared.graph_clock_rate();

        let mut wanted = ports
            .values()
            .flat_map(|port| {
                [false, true].into_iter().filter_map(move |midi| {
                    if !match midi {
                        true => port.midi_enabled,
                        false => port.kind.channels() != 0 && rate > 0 && frames > 0,
                    } {
                        return None;
                    }

                    Some(Wanted {
                        order: port.order,
                        port: port.id,
                        direction: port.direction,
                        name: port.name.clone(),
                        midi,
                        rate: if midi { 0 } else { rate },
                        frames: if midi { 0 } else { frames },
                    })
                })
            })
            .collect::<Vec<_>>();

        wanted.sort_by_key(|wanted| (wanted.order, wanted.port, wanted.midi));
        self.assign(wanted)
    }

    /// The numbering, over a list of ports that is already in the desk's order.
    fn assign(&mut self, wanted: Vec<Wanted>) -> Vec<Made> {
        self.streams.retain(|key, _| {
            wanted
                .iter()
                .any(|wanted| (wanted.port, wanted.midi) == *key)
        });

        wanted
            .into_iter()
            .map(|wanted| {
                let next = &mut self.next;

                let stream = *self
                    .streams
                    .entry((wanted.port, wanted.midi))
                    .or_insert_with(|| {
                        let stream = StreamId::new(*next);
                        *next += 1;
                        stream
                    });

                Made {
                    port: wanted.port,
                    stream,
                    name: wanted.name,
                    midi: wanted.midi,
                    rate: wanted.rate,
                    frames: wanted.frames,
                    accepts: matches!(wanted.direction, Direction::Input),
                }
            })
            .collect()
    }
}

/// One restatement, as it goes on the wire.
pub(super) fn wire(made: &[Made]) -> peer::Offers<'_> {
    peer::Offers {
        offers: made
            .iter()
            .map(|made| peer::Offer {
                stream: made.stream,
                name: &made.name,
                midi: made.midi,
                rate: made.rate,
                frames: made.frames,
                accepts: made.accepts,
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use api::{Direction, PortId};
    use peer::StreamId;

    use crate::network::LinkId;

    use super::{Made, Offering, Wanted};

    fn port(order: u32, id: u64, direction: Direction, name: &str) -> Wanted {
        Wanted {
            order,
            port: PortId::new(id),
            direction,
            name: name.to_owned(),
            midi: true,
            rate: 0,
            frames: 0,
        }
    }

    #[test]
    fn a_port_offers_each_enabled_format_independently() {
        for kind in [api::Kind::None, api::Kind::Mono, api::Kind::Stereo] {
            for midi_enabled in [false, true] {
                for clocked in [false, true] {
                    let config = crate::config::Config::new();
                    let shared = crate::shared::Shared::from_config(
                        &config,
                        std::sync::Arc::new(crate::storage::Memory::new()),
                    )
                    .unwrap();
                    let state = shared.shared();
                    let engine = crate::network::Engine::default();
                    let mut offering = Offering::new(LinkId::next());

                    if clocked {
                        state.set_graph_rate(48_000);
                        state.set_graph_quantum(128);
                    }

                    let port = state.add_port(Direction::Input, kind, midi_enabled);
                    let made = offering.restate(&state, &engine).expect("first offer");
                    let audio = kind != api::Kind::None && clocked;

                    assert_eq!(made.len(), usize::from(audio) + usize::from(midi_enabled));
                    assert_eq!(made.iter().any(|made| !made.midi), audio);
                    assert_eq!(made.iter().any(|made| made.midi), midi_enabled);

                    for made in made {
                        assert_eq!(made.port, port);
                        assert!(made.accepts);
                        assert_eq!(made.frames, if made.midi { 0 } else { 128 });
                        assert_eq!(made.rate, if made.midi { 0 } else { 48_000 });
                    }

                    assert!(offering.restate(&state, &engine).is_none());
                }
            }
        }
    }

    #[test]
    fn changing_one_format_keeps_the_other_streams_identity() {
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(
            &config,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let state = shared.shared();
        let engine = crate::network::Engine::default();
        let mut offering = Offering::new(LinkId::next());
        state.set_graph_rate(48_000);
        state.set_graph_quantum(128);
        let port = state.add_port(Direction::Input, api::Kind::Stereo, true);

        let first = offering
            .restate(&state, &engine)
            .expect("both formats")
            .to_vec();
        assert_eq!(first.len(), 2);
        let audio = first.iter().find(|made| !made.midi).unwrap().stream;
        let midi = first.iter().find(|made| made.midi).unwrap().stream;
        assert_ne!(audio, midi);

        state.set_port_kind(port, api::Kind::None);
        let second = offering.restate(&state, &engine).expect("audio withdrawn");
        assert_eq!(second.len(), 1);
        assert_eq!(second[0].stream, midi);
        assert_eq!(engine.own().len(), 1);

        state.set_port_kind(port, api::Kind::Mono);
        let third = offering.restate(&state, &engine).expect("audio restored");
        assert_eq!(third.len(), 2);
        let new_audio = third.iter().find(|made| !made.midi).unwrap().stream;
        assert_ne!(new_audio, audio, "withdrawn stream numbers are not reused");
        assert_eq!(third.iter().find(|made| made.midi).unwrap().stream, midi);

        state.set_port_config(
            port,
            api::ConfigField::MidiEnabled.key(),
            api::value_of(&false).unwrap(),
        );
        let fourth = offering.restate(&state, &engine).expect("MIDI withdrawn");
        assert_eq!(fourth.len(), 1);
        assert_eq!(fourth[0].stream, new_audio);
        assert_eq!(engine.own().len(), 1);
    }

    /// **A port that has not moved keeps its number.** The far end wires by what
    /// it was told, so a restatement that renumbered around an insertion would
    /// silently re-point every wire after it — a keyboard arriving down the pipe
    /// the pedal was on, for as long as it took the redraw to reach the desk it
    /// was drawn on.
    #[test]
    fn a_port_that_has_not_moved_keeps_its_number() {
        let mut offering = Offering::new(LinkId::next());

        let first = offering.assign(vec![
            port(0, 1, Direction::Input, "keys"),
            port(1, 2, Direction::Output, "synth"),
        ]);

        let second = offering.assign(vec![
            port(0, 1, Direction::Input, "keys"),
            port(1, 3, Direction::Input, "pedal"),
            port(2, 2, Direction::Output, "synth"),
        ]);

        assert_eq!(second[0].stream, first[0].stream);
        assert_eq!(second[2].stream, first[1].stream);

        assert!(!first.iter().any(|made| made.stream == second[1].stream));
    }

    /// **A number a port gave up is not handed to the next one.** A far end that
    /// heard the withdrawal a moment late would be sending into what it thought
    /// was one port and is now another, which is the one failure a restatement
    /// cannot be noticed to have caused.
    #[test]
    fn a_number_is_not_reused() {
        let mut offering = Offering::new(LinkId::next());

        let first = offering.assign(vec![
            port(0, 1, Direction::Input, "keys"),
            port(1, 2, Direction::Input, "pedal"),
        ]);

        let second = offering.assign(vec![
            port(0, 1, Direction::Input, "keys"),
            port(1, 3, Direction::Input, "pads"),
        ]);

        assert_eq!(second[0].stream, first[0].stream);
        assert_ne!(second[1].stream, first[1].stream);
    }

    /// **What this desk takes in is somewhere the far end can send to.** Turned
    /// around on the way out exactly as it is turned around on the way in, and
    /// the one thing that decides which way a pipe carries: read the wrong way,
    /// every wire on the link is a destination offered as a source.
    #[test]
    fn an_input_is_offered_as_somewhere_to_send() {
        let mut offering = Offering::new(LinkId::next());

        let made = offering.assign(vec![
            port(0, 1, Direction::Input, "keys"),
            port(1, 2, Direction::Output, "synth"),
        ]);

        assert!(made[0].accepts);
        assert!(!made[1].accepts);
    }

    /// **A pass that changes nothing says nothing.**
    #[test]
    fn a_pass_that_changes_nothing_says_nothing() {
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(
            &config,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let state = shared.shared();
        let engine = crate::network::Engine::default();

        let mut offering = Offering::new(LinkId::next());

        assert_eq!(
            offering.restate(&state, &engine).map(<[Made]>::to_vec),
            Some(Vec::new()),
            "a desk offering nothing never said so"
        );

        assert!(offering.restate(&state, &engine).is_none());
        assert!(offering.restate(&state, &engine).is_none());

        state.add_port(Direction::Input, api::Kind::None, true);

        let made = offering
            .restate(&state, &engine)
            .expect("a port appeared and nothing was said")
            .to_vec();

        assert_eq!(made.len(), 1);

        assert!(offering.restate(&state, &engine).is_none());

        state.add_port(Direction::Input, api::Kind::None, true);
        assert_eq!(
            offering
                .restate(&state, &engine)
                .expect("a second port")
                .len(),
            2
        );

        assert!(offering.restate(&state, &engine).is_none());
    }

    /// A desk with no MIDI on it offers nothing, and numbering starts from one
    /// when the first port arrives.
    #[test]
    fn a_desk_with_nothing_on_it_offers_nothing() {
        let mut offering = Offering::new(LinkId::next());

        assert!(offering.assign(Vec::new()).is_empty());

        let made = offering.assign(vec![port(0, 1, Direction::Input, "keys")]);
        assert_eq!(made[0].stream, StreamId::new(1));
    }
}
