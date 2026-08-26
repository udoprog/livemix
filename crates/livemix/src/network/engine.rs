//! What livemix reads from the network and writes to it.
//!
//! **The mixer reads from this; it does not run inside it.** What a cycle sees
//! is a port with something to deliver, and nothing in the mixer learns the word
//! "peer" — see this module's parent for why that is the seam and what happens
//! if it moves.
//!
//! # What is here so far
//!
//! The stream table: which runs of signal a link is carrying, which way, and the
//! handover each one is read through. What *decides* that a stream exists is
//! offering, which is a later item; what is here is what an offer would fill in,
//! and what a frame arriving on a stream nobody has claimed is answered with —
//! which is nothing, deliberately. A link is between two builds that may not
//! agree about what is offered yet, so a frame for a stream this end has not
//! opened is ordinary rather than an error.

use std::collections::HashMap;

use parking_lot::Mutex;
use peer::StreamId;

use super::messages::{Messages, Receiver, Sender};
use super::stream::{Arriving, LinkId, Sending, Stream};

/// How much one stream's handover holds.
///
/// A MIDI message is three bytes and a run is a chord, so this is thousands of
/// them: what it is sized against is not throughput but *a reader that missed
/// its turn* — a cycle that overran, a task that was descheduled — and the cost
/// of being generous is a few kilobytes per stream on a desk with a handful.
const STREAM_BYTES: usize = 16 * 1024;

/// One stream arriving from a link.
struct Inbound {
    /// What has arrived and what has not; see [`Arriving`].
    arriving: Arriving,
    /// The writing end of the handover. The reading end is the audio thread's.
    tx: Sender,
}

/// One stream leaving for a link.
struct Outbound {
    /// What has been sent; see [`Sending`].
    sending: Sending,
    /// The reading end of the handover. The writing end is whoever is producing
    /// the signal — the audio thread for a port, the control plane for a device.
    rx: Receiver,
}

/// The streams a machine is carrying, both ways.
#[derive(Default)]
pub(crate) struct Engine {
    /// Behind one lock rather than one per stream, and taken on the *network's*
    /// side only: the audio thread holds its own end of a handover and never
    /// looks in here. What this protects is the table, which moves when a link
    /// offers or withdraws something — rarely, and never in a cycle.
    inbound: Mutex<HashMap<Stream, Inbound>>,
    outbound: Mutex<HashMap<Stream, Outbound>>,
    /// The reading end of each inbound handover, until something claims it.
    ///
    /// An offer arrives on the socket and the thing that will *read* it is
    /// whatever gets wired to it, which happens later and elsewhere. Held here
    /// in between rather than handed to the socket, which has nothing to do with
    /// it, and taken by [`Engine::claim`].
    claimed: Mutex<HashMap<Stream, Receiver>>,
}

impl Engine {
    /// Claim a stream arriving from `peer`, answering the end to read it from.
    ///
    /// Claiming again replaces what was there, which is what an offer withdrawn
    /// and made again is: the messages in the old handover belong to a stream
    /// that no longer exists.
    pub(crate) fn open_inbound(&self, link: LinkId, stream: StreamId) -> Receiver {
        let (tx, rx) = Messages::with_bytes(STREAM_BYTES);

        self.inbound.lock().insert(
            Stream { link, stream },
            Inbound {
                arriving: Arriving::default(),
                tx,
            },
        );

        rx
    }

    /// Claim a stream leaving for `peer`, answering the end to write it to.
    pub(crate) fn open_outbound(&self, link: LinkId, stream: StreamId) -> Sender {
        let (tx, rx) = Messages::with_bytes(STREAM_BYTES);

        self.outbound.lock().insert(
            Stream { link, stream },
            Outbound {
                sending: Sending::default(),
                rx,
            },
        );

        tx
    }

    /// Take the reading end of an inbound stream, if nothing has yet.
    ///
    /// `None` for a stream nobody offered, and for one already claimed: there is
    /// one reader, and two would each get half the messages.
    pub(crate) fn claim(&self, link: LinkId, stream: StreamId) -> Option<Receiver> {
        self.claimed.lock().remove(&Stream { link, stream })
    }

    /// The same, named the way the thing that wires it knows the stream.
    ///
    /// **By the global id the port was published under**, because that is what
    /// the other end of this has: a rule matches a port in the patchbay, and
    /// what it comes back with is an [`api::GlobalId`] and nothing about links
    /// or streams. Walked rather than reversed — a link carries a handful of
    /// streams and this runs when somebody edits a rule, so the map is short and
    /// the pass is rare.
    pub(crate) fn claim_at(&self, id: api::GlobalId) -> Option<Receiver> {
        let mut claimed = self.claimed.lock();

        let key = *claimed
            .keys()
            .find(|key| super::remote::port_of(key.link, key.stream) == id)?;

        claimed.remove(&key)
    }

    /// Give one back, for a port that is no longer wired to it.
    ///
    /// **Not dropped**, which is what taking one and letting it go would be: the
    /// writing end is still in the inbound table and still being fed by the
    /// link, so a receiver thrown away is a stream that goes on arriving with
    /// nowhere to arrive, and re-wiring the same rule an hour later would find
    /// nothing to claim. What ends a stream is the link ending, and that is
    /// [`Engine::close`].
    ///
    /// Whatever is waiting in it is left waiting. A run collected before the
    /// rule was untied belongs to the moment it arrived, and the next reader
    /// starts from wherever the ring is — which is the same thing that happens
    /// to a port nobody drained for a few cycles.
    pub(crate) fn release(&self, id: api::GlobalId, rx: Receiver) {
        let inbound = self.inbound.lock();

        // Only where the stream is still one this link carries. A rule untied at
        // the same moment the peer withdrew the offer has nothing to give back
        // to, and putting it in `claimed` would leave an entry `close` has
        // already been past.
        let Some(key) = inbound
            .keys()
            .find(|key| super::remote::port_of(key.link, key.stream) == id)
        else {
            return;
        };

        self.claimed.lock().insert(*key, rx);
    }

    /// Forget every stream on one link.
    ///
    /// Called when a link goes, because a stream is only meaningful on the
    /// socket it was offered on: what is waiting in a handover belongs to a
    /// conversation that has ended, and delivering it when the link comes back
    /// would be playing a chord from before the outage.
    pub(crate) fn close(&self, link: LinkId) {
        self.inbound.lock().retain(|stream, _| stream.link != link);
        self.outbound.lock().retain(|stream, _| stream.link != link);
        self.claimed.lock().retain(|stream, _| stream.link != link);
    }

    /// Take what a link says it is sending, and open a handover for each.
    ///
    /// **Restated whole**, so what has to be true afterwards is that this end's
    /// streams for the link are exactly the ones named: anything else it was
    /// carrying has been withdrawn, and its handover goes with it rather than
    /// waiting for signal that is not coming.
    ///
    /// Answers what the patchbay should now show for this link, which the caller
    /// publishes: what belongs in shared state is not this module's to decide,
    /// and answering it is what makes the deciding testable.
    pub(crate) fn offered(
        &self,
        link: LinkId,
        offers: &peer::Offers<'_>,
    ) -> Vec<super::remote::Shown> {
        let mut inbound = self.inbound.lock();
        let mut shown = Vec::with_capacity(offers.offers.len());

        for offer in &offers.offers {
            let key = Stream {
                link,
                stream: offer.stream,
            };

            // Left alone where it is already open, because re-opening would
            // throw away whatever is waiting in it — a restatement that named
            // the same streams would drop a chord for saying nothing new.
            inbound.entry(key).or_insert_with(|| {
                let (tx, rx) = Messages::with_bytes(STREAM_BYTES);
                self.claimed.lock().insert(key, rx);

                Inbound {
                    arriving: Arriving::default(),
                    tx,
                }
            });

            shown.push(super::remote::Shown {
                stream: offer.stream,
                name: offer.name.to_owned(),
                midi: offer.midi,
                accepts: offer.accepts,
            });
        }

        inbound.retain(|stream, _| {
            stream.link != link
                || offers
                    .offers
                    .iter()
                    .any(|offer| offer.stream == stream.stream)
        });

        shown
    }

    /// Take one run that arrived from `peer`.
    ///
    /// A frame for a stream this end has not claimed is dropped and is not an
    /// error: two builds either side of a link do not agree about what is
    /// offered at the same instant, and a withdrawal in flight past a run is
    /// ordinary weather.
    pub(crate) fn carried(&self, link: LinkId, frame: &peer::Frame<'_>) {
        let mut inbound = self.inbound.lock();

        let Some(entry) = inbound.get_mut(&Stream {
            link,
            stream: frame.stream,
        }) else {
            return;
        };

        if !entry.arriving.take(frame.seq) {
            return;
        }

        entry.tx.send_run(frame.messages);
    }

    /// Build the next run for every stream leaving for `peer`.
    ///
    /// `out` is reused across wakeups, which is why it is handed in: this is the
    /// network's side and allocating is allowed, but doing it seven hundred and
    /// fifty times a second for a link that is usually quiet is not.
    ///
    /// A stream with nothing waiting produces no frame at all, so a quiet link
    /// costs one lock and a walk of a very short map.
    pub(crate) fn outgoing(&self, link: LinkId, out: &mut Vec<(StreamId, u64, Vec<u8>)>) {
        out.clear();

        let mut outbound = self.outbound.lock();

        for (stream, entry) in outbound.iter_mut() {
            if stream.link != link {
                continue;
            }

            let mut messages = Vec::new();

            if entry.rx.take_run(&mut messages) == 0 {
                continue;
            }

            out.push((stream.stream, entry.sending.next(), messages));
        }
    }
}

impl Engine {
    /// Take what a link says it is sending, and put it where the patchbay looks.
    ///
    /// The two halves of hearing an offer: the handover, which is this module's,
    /// and the node the far end appears as, which is shared state's. Joined here
    /// rather than in the socket, so that neither end of a link has to remember
    /// to do both.
    pub(crate) fn offered_from(
        &self,
        shared: &crate::shared::SharedState<'_>,
        link: LinkId,
        name: &str,
        offers: &peer::Offers<'_>,
    ) {
        let shown = self.offered(link, offers);
        let (node, ports) = super::remote::publish(link, name, &shown);

        // The node first, because a port names one: a patchbay handed a port
        // whose node it has never heard of has half of something to draw.
        let live = ports.iter().map(|port| port.id).collect::<Vec<_>>();
        shared.upsert_graph_node(node);

        for port in ports {
            shared.upsert_graph_port(port);
        }

        // And what this link used to offer and no longer does. By the identifier
        // rather than by a table, which is what putting the link in it bought.
        let stale = shared
            .graph_ports()
            .lock()
            .keys()
            .copied()
            .filter(|&id| super::remote::belongs_to(id, link) && !live.contains(&id))
            .collect::<Vec<_>>();

        for id in stale {
            shared.remove_graph_port(id);
        }
    }

    /// Take down everything a link had in the patchbay, and everything it was
    /// carrying.
    ///
    /// **Removed here and nowhere else.** A peer that is *down* keeps its ports,
    /// because a rule naming one has to survive that — what is stored is the
    /// name, not the connection. What this is for is a link that has *gone*: the
    /// row was deleted, or livemix is stopping.
    pub(crate) fn withdraw(&self, shared: &crate::shared::SharedState<'_>, link: LinkId) {
        self.close(link);

        let stale = shared
            .graph_ports()
            .lock()
            .keys()
            .copied()
            .filter(|&id| super::remote::belongs_to(id, link))
            .collect::<Vec<_>>();

        for id in stale {
            shared.remove_graph_port(id);
        }

        shared.remove_graph_node(super::remote::node_of(link));
    }
}

#[cfg(test)]
mod tests {
    use peer::StreamId;

    use super::Engine;
    use crate::network::stream::LinkId;

    fn drained(rx: &mut super::Receiver) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        rx.drain(&mut |message| out.push(message.to_vec()));
        out
    }

    /// **A stream is claimed by the identifier its port was published under**,
    /// because that is the only name the thing doing the wiring has: a rule
    /// matches a port in the patchbay and comes back with a global id, knowing
    /// nothing about links or streams.
    #[test]
    fn a_stream_is_claimed_by_the_port_it_was_published_as() {
        let engine = Engine::default();
        let link = LinkId::next();

        let offers = peer::Offers {
            offers: vec![peer::Offer {
                stream: StreamId::new(4),
                name: "keys",
                midi: true,
                accepts: false,
            }],
        };

        engine.offered(link, &offers);

        let at = crate::network::remote::port_of(link, StreamId::new(4));

        let Some(mut rx) = engine.claim_at(at) else {
            panic!("nothing to claim at the port it was published as");
        };

        // And once: two readers would each get half the messages.
        assert!(engine.claim_at(at).is_none());

        // What arrives on the link comes out of the end that was claimed, which
        // is the whole of what a claim is for.
        engine.carried(
            link,
            &peer::Frame {
                stream: StreamId::new(4),
                seq: 1,
                // Length-prefixed, which is what a run is on the wire and in
                // the handover alike; see `network::messages`.
                messages: &[3, 0, 0x90, 60, 100],
            },
        );

        assert_eq!(drained(&mut rx), [vec![0x90, 60, 100]]);
    }

    /// **A stream given back can be claimed again.** A rule untied is not a
    /// stream ended: the link is still carrying it and the writing end is still
    /// in the table, so a receiver dropped instead of returned would be a port
    /// that could never be wired to that peer again without the peer restating
    /// its offer.
    #[test]
    fn a_stream_given_back_can_be_claimed_again() {
        let engine = Engine::default();
        let link = LinkId::next();

        engine.offered(
            link,
            &peer::Offers {
                offers: vec![peer::Offer {
                    stream: StreamId::new(4),
                    name: "keys",
                    midi: true,
                    accepts: false,
                }],
            },
        );

        let at = crate::network::remote::port_of(link, StreamId::new(4));

        let rx = engine.claim_at(at).expect("a stream to claim");
        engine.release(at, rx);

        assert!(engine.claim_at(at).is_some());
    }

    /// And a link that has gone takes its streams with it, so what is given back
    /// after the fact is let go rather than left in a table nothing will walk
    /// again.
    #[test]
    fn a_stream_given_back_after_the_link_went_is_let_go() {
        let engine = Engine::default();
        let link = LinkId::next();

        engine.offered(
            link,
            &peer::Offers {
                offers: vec![peer::Offer {
                    stream: StreamId::new(4),
                    name: "keys",
                    midi: true,
                    accepts: false,
                }],
            },
        );

        let at = crate::network::remote::port_of(link, StreamId::new(4));
        let rx = engine.claim_at(at).expect("a stream to claim");

        engine.close(link);
        engine.release(at, rx);

        assert!(engine.claim_at(at).is_none());
    }

    /// **A run put in one end comes out the other**, which is the whole of what
    /// the engine is: two handovers and a table saying which stream is which.
    /// The wire between them is `peer::Frame`, and it is left out here on
    /// purpose — what this asserts is that the two ends agree about the shape,
    /// which is the half a socket cannot fix.
    #[test]
    fn a_run_crosses_from_one_side_to_the_other() {
        let sender = Engine::default();
        let receiver = Engine::default();

        let far = LinkId::next();
        let stream = StreamId::new(7);

        let mut tx = sender.open_outbound(far, stream);
        let mut rx = receiver.open_inbound(far, stream);

        assert!(tx.send(&[0x90, 60, 100]));
        assert!(tx.send(&[0x80, 60, 0]));

        let mut runs = Vec::new();
        sender.outgoing(far, &mut runs);

        assert_eq!(runs.len(), 1, "one stream had something to say");

        for (stream, seq, messages) in &runs {
            receiver.carried(
                far,
                &peer::Frame {
                    stream: *stream,
                    seq: *seq,
                    messages,
                },
            );
        }

        assert_eq!(drained(&mut rx), [vec![0x90, 60, 100], vec![0x80, 60, 0]]);

        // And a quiet wakeup says nothing at all.
        sender.outgoing(far, &mut runs);
        assert!(runs.is_empty());
    }

    /// **An offer opens a handover, and a restatement that drops one closes it.**
    /// What has to be true after a restatement is that this end's streams are
    /// exactly the ones named — anything else has been withdrawn, and holding
    /// its handover open would be waiting for signal that is not coming.
    #[test]
    fn an_offer_opens_a_stream_and_withdrawing_it_closes_one() {
        let engine = Engine::default();
        let link = LinkId::next();

        let one = StreamId::new(1);
        let two = StreamId::new(2);

        let shown = engine.offered(
            link,
            &peer::Offers {
                offers: vec![
                    peer::Offer {
                        stream: one,
                        name: "keys",
                        midi: true,
                        accepts: false,
                    },
                    peer::Offer {
                        stream: two,
                        name: "vocal",
                        midi: false,
                        accepts: false,
                    },
                ],
            },
        );

        assert_eq!(shown.len(), 2);

        let mut first = engine.claim(link, one).expect("stream one was offered");
        assert!(engine.claim(link, two).is_some());

        // One reader, because two would each get half the messages.
        assert!(engine.claim(link, one).is_none());

        // What arrives on a stream that is open reaches its reader.
        engine.carried(
            link,
            &peer::Frame {
                stream: one,
                seq: 1,
                messages: &[3, 0, 0x90, 60, 100],
            },
        );

        assert_eq!(drained(&mut first), [vec![0x90, 60, 100]]);

        // Restated without the second: the first is left exactly as it was —
        // re-opening it would throw away whatever is waiting — and the second is
        // gone.
        engine.offered(
            link,
            &peer::Offers {
                offers: vec![peer::Offer {
                    stream: one,
                    name: "keys",
                    midi: true,
                    accepts: false,
                }],
            },
        );

        engine.carried(
            link,
            &peer::Frame {
                stream: two,
                seq: 1,
                messages: &[3, 0, 0x90, 60, 100],
            },
        );

        engine.carried(
            link,
            &peer::Frame {
                stream: one,
                seq: 2,
                messages: &[3, 0, 0x80, 60, 0],
            },
        );

        assert_eq!(
            drained(&mut first),
            [vec![0x80, 60, 0]],
            "the stream that stayed offered lost its reader"
        );
    }

    /// A frame for a stream this end has not claimed is dropped rather than
    /// refused: the two ends of a link do not agree about what is offered at
    /// the same instant.
    #[test]
    fn a_frame_for_an_unknown_stream_is_ordinary() {
        let engine = Engine::default();

        engine.carried(
            LinkId::next(),
            &peer::Frame {
                stream: StreamId::new(7),
                seq: 1,
                messages: &[3, 0, 0x90, 60, 100],
            },
        );
    }

    /// **A peer's ports arrive in the patchbay and leave with the link.**
    ///
    /// The patchbay is livemix's model of *things out there you can wire to*,
    /// and a peer's offers are exactly that — so what this asserts is that they
    /// land in the same place an interface's ports do, which is what makes every
    /// mechanism already there work on them unchanged.
    #[test]
    fn what_a_peer_offers_is_something_the_patchbay_can_see() {
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(&config).unwrap();
        let state = shared.shared();

        let engine = Engine::default();
        let link = LinkId::next();

        engine.offered_from(
            &state,
            link,
            "stage left",
            &peer::Offers {
                offers: vec![
                    peer::Offer {
                        stream: StreamId::new(1),
                        name: "keys",
                        midi: true,
                        accepts: false,
                    },
                    peer::Offer {
                        stream: StreamId::new(2),
                        name: "pads",
                        midi: true,
                        accepts: false,
                    },
                ],
            },
        );

        assert_eq!(state.graph_nodes().lock().len(), 1);
        assert_eq!(state.graph_ports().lock().len(), 2);

        // Restated without one: that port goes and the other stays, because a
        // restatement is the whole list.
        engine.offered_from(
            &state,
            link,
            "stage left",
            &peer::Offers {
                offers: vec![peer::Offer {
                    stream: StreamId::new(1),
                    name: "keys",
                    midi: true,
                    accepts: false,
                }],
            },
        );

        assert_eq!(state.graph_ports().lock().len(), 1);

        // And the link going takes the rest with it, node and all.
        engine.withdraw(&state, link);

        assert!(state.graph_ports().lock().is_empty());
        assert!(state.graph_nodes().lock().is_empty());
    }

    /// **A link going takes its streams with it.** What is waiting in a handover
    /// belongs to a conversation that has ended, and delivering it when the link
    /// comes back would be playing a chord from before the outage.
    #[test]
    fn closing_a_link_forgets_what_it_was_carrying() {
        let engine = Engine::default();

        let far = LinkId::next();
        let stream = StreamId::new(7);

        let mut rx = engine.open_inbound(far, stream);
        let mut tx = engine.open_outbound(far, stream);

        assert!(tx.send(&[0xb0, 7, 64]));

        engine.close(far);

        // Nothing is offered for sending any more...
        let mut runs = Vec::new();
        engine.outgoing(far, &mut runs);
        assert!(runs.is_empty());

        // ...and nothing arriving reaches a handover that is no longer claimed.
        engine.carried(
            far,
            &peer::Frame {
                stream,
                seq: 1,
                messages: &[3, 0, 0x90, 60, 100],
            },
        );

        assert!(drained(&mut rx).is_empty());
    }
}
