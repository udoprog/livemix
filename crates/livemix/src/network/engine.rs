//! What livemix reads from the network and writes to it.
//!
//! The mixer reads from this and does not run inside it: a cycle sees a port with
//! something to deliver, and nothing in the mixer learns the word "peer". See
//! this module's parent for why that is the seam.
//!
//! What is here is the stream table — which runs of signal a link is carrying,
//! which way, and the handover each is read through. A frame arriving on a stream
//! nobody has claimed is deliberately answered with nothing: the two ends may not
//! agree about what is offered yet.

use std::collections::HashMap;

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use parking_lot::Mutex;
use peer::StreamId;

use super::messages::{Messages, Receiver, Sender};
use super::stream::{Arriving, LinkId, Offered, Sending, Stream};

/// How much one stream's handover holds.
const STREAM_BYTES: usize = 16 * 1024;

/// How many blocks of audio one stream's handover holds.
const STREAM_BLOCKS: usize = 8;

/// The handover one stream needs, sized for what it carries.
fn handover(frames: u32) -> (Sender, Receiver) {
    match frames {
        0 => Messages::with_bytes(STREAM_BYTES),
        frames => {
            let block = frames as usize * size_of::<f32>();
            Messages::with_message(block * STREAM_BLOCKS, block)
        }
    }
}

/// One stream arriving from a link.
struct Inbound {
    arriving: Arriving,
    jitter: super::jitter::Jitter,
    tx: Sender,
}

/// One stream leaving for a link.
struct Outbound {
    sending: Sending,
    rx: Receiver,
}

/// The streams a machine is carrying, both ways.
#[derive(Default)]
pub(crate) struct Engine {
    inbound: Mutex<HashMap<Stream, Inbound>>,
    outbound: Mutex<HashMap<Stream, Outbound>>,
    claimed: Mutex<HashMap<Stream, Receiver>>,
    writing: Mutex<HashMap<Stream, Sender>>,
    own: Mutex<HashMap<Stream, (api::PortId, bool)>>,
    tokens: Mutex<HashMap<u64, LinkId>>,
    seen: Mutex<HashMap<LinkId, std::time::Instant>>,
    jitter: AtomicU32,
    frames: Mutex<HashMap<Stream, u32>>,
    whose: Mutex<HashMap<LinkId, super::remote::Whose>>,
    bells: Mutex<HashMap<LinkId, Arc<tokio::sync::Notify>>>,
    skipped: Mutex<HashMap<LinkId, u64>>,
}

/// What one link has to send, and the buffers it said it with last time.
#[derive(Default)]
pub(crate) struct Runs {
    ready: Vec<Outgoing>,
    spare: Vec<Vec<u8>>,
}

impl Runs {
    /// What is waiting to go.
    pub(crate) fn iter(&self) -> impl Iterator<Item = &Outgoing> {
        self.ready.iter()
    }

    /// Take back the buffers of everything that has been sent.
    fn recycle(&mut self) {
        for run in self.ready.drain(..) {
            self.spare.push(run.messages);
        }
    }
}

/// One run, ready to go on the wire.
pub(crate) struct Outgoing {
    pub(crate) stream: StreamId,
    pub(crate) mine: bool,
    pub(crate) seq: u64,
    pub(crate) messages: Vec<u8>,
}

/// The global id one stream is published in the patchbay under, or a number
/// nothing matches for one that is not published at all.
fn published_as(whose: Option<super::remote::Whose>, key: Stream) -> api::GlobalId {
    let nothing = api::GlobalId::new(0);

    match key.offered {
        Offered::There => whose
            .and_then(|whose| super::remote::port_of(whose, key.stream))
            .unwrap_or(nothing),
        Offered::Here => nothing,
    }
}

impl Engine {
    /// Claim a stream arriving from `peer`, answering the end to read it from.
    pub(crate) fn open_inbound(&self, key: Stream) -> Receiver {
        let (tx, rx) = handover(0);
        self.frames.lock().insert(key, 0);

        self.inbound.lock().insert(
            key,
            Inbound {
                arriving: Arriving::default(),
                jitter: super::jitter::Jitter::default(),
                tx,
            },
        );

        rx
    }

    /// Claim a stream leaving for `peer`, answering the end to write it to.
    pub(crate) fn open_outbound(&self, key: Stream) -> Sender {
        let (tx, rx) = handover(0);
        self.frames.lock().insert(key, 0);

        self.outbound.lock().insert(
            key,
            Outbound {
                sending: Sending::default(),
                rx,
            },
        );

        tx
    }

    /// Take the reading end of an inbound stream, if nothing has yet.
    pub(crate) fn claim(&self, key: Stream) -> Option<Receiver> {
        self.claimed.lock().remove(&key)
    }

    /// Which stream a port in the patchbay is, if it is one at all.
    pub(crate) fn stream_at(&self, id: api::GlobalId) -> Option<Stream> {
        let held = self.whose.lock().clone();

        // A link that has not said whose it is falls back to being its own, for
        // the reason `Whose::of` gives: it is what a machine with no name of its
        // own gets, and it keeps this answerable rather than absent.
        let at = |key: &Stream| {
            let whose = held
                .get(&key.link)
                .copied()
                .unwrap_or_else(|| super::remote::Whose::of(None, key.link));

            published_as(Some(whose), *key) == id
        };

        let inbound = self.inbound.lock();

        if let Some(key) = inbound.keys().find(|key| at(key)) {
            return Some(*key);
        }

        let outbound = self.outbound.lock();
        outbound.keys().find(|key| at(key)).copied()
    }

    /// Give one back, for a port that is no longer wired to it.
    pub(crate) fn release(&self, key: Stream, rx: Receiver) {
        // Only where the stream is still one this link carries. A rule untied at
        // the same moment the peer withdrew the offer has nothing to give back
        // to, and putting it in `claimed` would leave an entry `close` has
        // already been past.
        if !self.inbound.lock().contains_key(&key) {
            return;
        }

        self.claimed.lock().insert(key, rx);
    }

    /// Forget every stream on one link.
    fn flush(&self, link: LinkId) {
        let mut inbound = self.inbound.lock();
        let mut ready = Vec::new();

        for (stream, entry) in inbound.iter_mut() {
            if stream.link != link {
                continue;
            }

            entry.jitter.flush(&mut ready);

            for (seq, messages) in ready.drain(..) {
                if entry.arriving.take(seq) {
                    entry.tx.send_run(&messages);
                }
            }
        }
    }

    pub(crate) fn close(&self, link: LinkId) {
        self.flush(link);

        self.inbound.lock().retain(|stream, _| stream.link != link);
        self.outbound.lock().retain(|stream, _| stream.link != link);
        self.claimed.lock().retain(|stream, _| stream.link != link);
        self.writing.lock().retain(|stream, _| stream.link != link);
        self.own.lock().retain(|stream, _| stream.link != link);
        self.frames.lock().retain(|stream, _| stream.link != link);
        self.whose.lock().remove(&link);
        self.bells.lock().remove(&link);
        self.tokens.lock().retain(|_, held| *held != link);
        self.seen.lock().remove(&link);

        // Whatever this link's feeds had skipped and nobody had asked about
        // yet. A conversation that ends takes its faults with it: the link that
        // would have reported them is gone, a new one is a new `LinkId` and
        // counts from nothing, and an entry left here is one nothing will ever
        // read again. See `Engine::skipped`.
        self.skipped.lock().remove(&link);
    }

    /// Take what a link says it is sending, and open a handover for each.
    pub(crate) fn offered(
        &self,
        link: LinkId,
        clock: (u32, u32),
        offers: &peer::Offers<'_>,
    ) -> Vec<super::remote::Shown> {
        let (rate, frames) = clock;

        let mut inbound = self.inbound.lock();
        let mut shown = Vec::with_capacity(offers.offers.len());

        let mut outbound = self.outbound.lock();

        for offer in &offers.offers {
            // An offer this end cannot take is refused: there is no resampler on this
            // path, and a block of forty-eight thousand played at forty-four is the
            // same audio a semitone flat. A rate of zero is a desk whose graph has
            // not started, and the far end restates whole. The block is the same
            // question asked about time: two graphs at one rate and different quanta
            // is an ordinary way to be set up.
            if !offer.midi && (offer.rate != rate || offer.frames != frames) {
                tracing::debug!(
                    rate = offer.rate,
                    frames = offer.frames,
                    ours = ?(rate, frames),
                    "Refused an offer this desk is not clocked for"
                );

                continue;
            }

            // Their numbering, because they made the offer. See `Offered`.
            let key = Stream {
                link,
                offered: Offered::There,
                stream: offer.stream,
            };

            // Which table an offer opens is which way it points, so one read the wrong
            // way is a handover nothing writes to. Left alone where it is already
            // open, or a restatement naming the same streams would drop a chord.
            self.frames.lock().insert(key, offer.frames);

            match offer.accepts {
                false => {
                    inbound.entry(key).or_insert_with(|| {
                        let (tx, rx) = handover(offer.frames);
                        self.claimed.lock().insert(key, rx);

                        Inbound {
                            arriving: Arriving::default(),
                            jitter: super::jitter::Jitter::default(),
                            tx,
                        }
                    });
                }
                true => {
                    outbound.entry(key).or_insert_with(|| {
                        let (tx, rx) = handover(offer.frames);
                        self.writing.lock().insert(key, tx);

                        Outbound {
                            sending: Sending::default(),
                            rx,
                        }
                    });
                }
            }

            shown.push(super::remote::Shown {
                stream: offer.stream,
                name: offer.name.to_owned(),
                midi: offer.midi,
                frames: offer.frames,
                accepts: offer.accepts,
            });
        }

        // And what this link used to offer and no longer does — only what they
        // offered, this end's own streams being none of its business. What was
        // taken, not what was offered: an offer refused for its rate has no stream.
        let named = |stream: &Stream| {
            stream.link != link
                || stream.offered != Offered::There
                || shown.iter().any(|shown| shown.stream == stream.stream)
        };

        inbound.retain(|stream, _| named(stream));
        outbound.retain(|stream, _| named(stream));
        self.claimed.lock().retain(|stream, _| named(stream));
        self.writing.lock().retain(|stream, _| named(stream));

        shown
    }

    /// Take one run that arrived from `peer`.
    pub(crate) fn carried(&self, link: LinkId, frame: &peer::Frame<'_>) {
        let depth = self.jitter.load(Ordering::Relaxed);
        let mut inbound = self.inbound.lock();

        let Some(entry) = inbound.get_mut(&Stream {
            link,
            // Turned around: what the sender calls its own is this end's
            // "theirs". See `Offered::heard`.
            offered: Offered::heard(frame.mine),
            stream: frame.stream,
        }) else {
            return;
        };

        // **Nothing is held, so nothing is copied.** With no depth there is no
        // reordering to do, and a run handed straight out of the socket's own
        // buffer into the handover costs no allocation at all — which is the
        // default, and therefore the path worth not spending anything on.
        if depth == 0 {
            if entry.arriving.take(frame.seq) {
                entry.tx.send_run(frame.messages);
            }

            return;
        }

        // **Ordered before it is counted.** A run that took the long way round
        // arrived fine, so what `Arriving` should see is the order the network
        // would have delivered had it taken one way — otherwise every reorder is
        // counted as a run lost and a run late, which is two faults for
        // something that was neither. See `network::jitter`.
        let mut ready = Vec::new();
        entry
            .jitter
            .take(depth, frame.seq, frame.messages, &mut ready);

        for (seq, messages) in ready {
            if entry.arriving.take(seq) {
                entry.tx.send_run(&messages);
            }
        }
    }

    /// Say that something has been put in for a link to send.
    pub(crate) fn ring(&self) {
        for bell in self.bells.lock().values() {
            // A permit rather than a shout: a link that is busy right now finds
            // it waiting when it comes back, which is what makes this
            // impossible to miss rather than merely unlikely to be.
            bell.notify_one();
        }
    }

    /// Say that a feed threw blocks away to catch up with a backlog.
    pub(crate) fn skipped(&self, link: LinkId, blocks: u32) {
        if blocks == 0 {
            return;
        }

        *self.skipped.lock().entry(link).or_default() += u64::from(blocks);
    }

    /// What one link has failed to carry since this was last asked.
    pub(crate) fn faults(&self, link: LinkId) -> api::PeerFaults {
        let mut faults = api::PeerFaults::default();

        for (stream, entry) in self.inbound.lock().iter_mut() {
            if stream.link != link {
                continue;
            }

            let (lost, late) = entry.arriving.take_faults();
            faults.lost += lost;
            faults.late += late;

            // The handover's own count, which is a different fault from either:
            // these arrived and this machine had nowhere to put them. See
            // `api::PeerFaults::dropped`.
            faults.dropped += u64::from(entry.tx.take_dropped());
        }

        // And what the audio thread threw away catching up, which is the same
        // fault from the other side of the handover; see `Engine::skipped`.
        if let Some(skipped) = self.skipped.lock().remove(&link) {
            faults.dropped += skipped;
        }

        faults
    }

    /// The bell one link listens to, made if it has none yet.
    pub(crate) fn bell(&self, link: LinkId) -> Arc<tokio::sync::Notify> {
        self.bells.lock().entry(link).or_default().clone()
    }

    /// How many runs out of order a stream will wait through.
    pub(crate) fn set_jitter(&self, depth: u32) {
        self.jitter
            .store(depth.min(super::jitter::MAX_DEPTH), Ordering::Relaxed);
    }

    /// Build the next run for every stream leaving for `peer`.
    pub(crate) fn outgoing(&self, link: LinkId, out: &mut Runs) {
        out.recycle();

        let mut outbound = self.outbound.lock();

        for (stream, entry) in outbound.iter_mut() {
            if stream.link != link {
                continue;
            }

            let mut messages = out.spare.pop().unwrap_or_default();
            messages.clear();

            if entry.rx.take_run(&mut messages) == 0 {
                out.spare.push(messages);
                continue;
            }

            out.ready.push(Outgoing {
                stream: stream.stream,
                mine: stream.offered.mine(),
                seq: entry.sending.next(),
                messages,
            });
        }
    }

    /// Take the writing end of an outbound stream, if nothing has yet.
    pub(crate) fn write(&self, key: Stream) -> Option<Sender> {
        self.writing.lock().remove(&key)
    }

    /// Give one back; see [`Engine::release`].
    pub(crate) fn release_writing(&self, key: Stream, tx: Sender) {
        if !self.outbound.lock().contains_key(&key) {
            return;
        }

        self.writing.lock().insert(key, tx);
    }

    /// Open a stream this end offered for one of its own ports.
    pub(crate) fn open_own(&self, key: Stream, port: api::PortId, accepts: bool, frames: u32) {
        self.own.lock().insert(key, (port, accepts));
        self.frames.lock().insert(key, frames);

        match accepts {
            true => {
                let mut inbound = self.inbound.lock();

                inbound.entry(key).or_insert_with(|| {
                    let (tx, rx) = handover(frames);
                    self.claimed.lock().insert(key, rx);

                    Inbound {
                        arriving: Arriving::default(),
                        jitter: super::jitter::Jitter::default(),
                        tx,
                    }
                });
            }
            false => {
                let mut outbound = self.outbound.lock();

                outbound.entry(key).or_insert_with(|| {
                    let (tx, rx) = handover(frames);
                    self.writing.lock().insert(key, tx);

                    Outbound {
                        sending: Sending::default(),
                        rx,
                    }
                });
            }
        }
    }

    /// Forget every stream this end offered on `link` that `kept` does not name.
    pub(crate) fn withdraw_own(&self, link: LinkId, kept: &[Stream]) {
        let kept = |stream: &Stream| {
            stream.link != link || stream.offered != Offered::Here || kept.contains(stream)
        };

        self.inbound.lock().retain(|stream, _| kept(stream));
        self.outbound.lock().retain(|stream, _| kept(stream));
        self.claimed.lock().retain(|stream, _| kept(stream));
        self.writing.lock().retain(|stream, _| kept(stream));
        self.own.lock().retain(|stream, _| kept(stream));
        self.frames.lock().retain(|stream, _| kept(stream));
    }

    /// Issue a token for one link, which is what lets it feed this machine's
    /// datagram socket.
    pub(crate) fn authorise(&self, link: LinkId) -> u64 {
        let token = rand::random();
        self.tokens.lock().insert(token, link);
        token
    }

    /// Note that a datagram arrived for one link.
    #[inline]
    pub(crate) fn datagram_seen(&self, link: LinkId) {
        self.seen.lock().insert(link, std::time::Instant::now());
    }

    /// How long ago one arrived, or `None` for a link none ever has.
    #[inline]
    pub(crate) fn datagram_since(&self, link: LinkId) -> Option<std::time::Duration> {
        Some(self.seen.lock().get(&link)?.elapsed())
    }

    /// When a datagram last arrived for any link.
    #[cfg(test)]
    pub(crate) fn datagram_last(&self) -> Option<std::time::Instant> {
        self.seen.lock().values().copied().max()
    }

    /// Which link a datagram claiming this token belongs to, if any.
    pub(crate) fn link_of(&self, token: u64) -> Option<LinkId> {
        self.tokens.lock().get(&token).copied()
    }

    /// How many samples are in one block on a stream, or zero for one carrying
    /// events.
    #[inline]
    pub(crate) fn frames_of(&self, key: Stream) -> u32 {
        self.frames.lock().get(&key).copied().unwrap_or(0)
    }

    /// Which of this desk's ports each stream this end offered was offered for.
    pub(crate) fn own(&self) -> Vec<(Stream, api::PortId, bool)> {
        self.own
            .lock()
            .iter()
            .map(|(&stream, &(port, accepts))| (stream, port, accepts))
            .collect()
    }
}

impl Engine {
    /// Take what a link says it is sending, and put it where the patchbay looks.
    pub(crate) fn offered_from(
        &self,
        shared: &crate::shared::SharedState<'_>,
        link: LinkId,
        machine: Option<api::MachineId>,
        name: &str,
        offers: &peer::Offers<'_>,
    ) {
        // **Whose these are, remembered before anything is published under it.**
        // Everything that turns an identifier back into a stream reads this, and
        // a link whose machine was not recorded would publish ports nothing
        // could resolve.
        let whose = super::remote::Whose::of(machine, link);
        self.whose.lock().insert(link, whose);

        // What this desk is clocked at, which is what an audio offer has to
        // agree with — both halves of it; see `Engine::offered`.
        let shown = self.offered(link, shared.graph_clock_rate(), offers);
        let (node, ports) = super::remote::publish(whose, name, &shown);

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
            .filter(|&id| super::remote::belongs_to(id, whose) && !live.contains(&id))
            .collect::<Vec<_>>();

        for id in stale {
            shared.remove_graph_port(id);
        }
    }

    /// Take down everything a link had in the patchbay, and everything it was
    /// carrying.
    pub(crate) fn withdraw(&self, shared: &crate::shared::SharedState<'_>, link: LinkId) {
        // Read before `close`, which forgets it: what is being taken down is
        // published under the machine, and the link is only how this end knows
        // which machine that was.
        let whose = self.whose.lock().get(&link).copied();
        self.close(link);

        let Some(whose) = whose else {
            // A link that never heard an offer published nothing, so there is
            // nothing to take down.
            return;
        };

        let stale = shared
            .graph_ports()
            .lock()
            .keys()
            .copied()
            .filter(|&id| super::remote::belongs_to(id, whose))
            .collect::<Vec<_>>();

        for id in stale {
            shared.remove_graph_port(id);
        }

        shared.remove_graph_node(super::remote::node_of(whose));
    }
}

#[cfg(test)]
mod tests {
    use peer::StreamId;

    use super::{Engine, Offered, Stream};

    /// What the desk in these tests is clocked at, which every audio offer here
    /// agrees with: what the refusal is about is asserted where it is about
    /// something, not by accident in every other test.
    const CLOCK: (u32, u32) = (48_000, 512);
    use crate::network::stream::LinkId;

    /// A stream the far end offered, which is what every offer in these tests
    /// is: this end's own are bound to the ports they were made for and never
    /// reach a table by number.
    fn theirs(link: LinkId, stream: StreamId) -> Stream {
        Stream {
            link,
            offered: Offered::There,
            stream,
        }
    }

    fn drained(rx: &mut super::Receiver) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        rx.drain(&mut |message| out.push(message.to_vec()));
        out
    }

    /// **What a link lost is asked for once and then gone**, summed across the
    /// link's streams and left alone by the link next door.
    #[test]
    fn what_a_link_lost_is_counted_once() {
        let engine = Engine::default();
        let link = LinkId::next();
        let other = LinkId::next();

        let one = StreamId::new(1);
        let two = StreamId::new(2);

        let mut rx = engine.open_inbound(theirs(link, one));
        let _second = engine.open_inbound(theirs(link, two));
        let _elsewhere = engine.open_inbound(theirs(other, one));

        let carried = |link: LinkId, stream: StreamId, seq: u64| {
            engine.carried(
                link,
                &peer::Frame {
                    stream,
                    mine: true,
                    seq,
                    messages: &[3, 0, 0x90, 60, 100],
                },
            );
        };

        // Nothing lost yet, and a link that is carrying perfectly says so with
        // a count of nothing rather than with nothing at all.
        carried(link, one, 1);
        assert_eq!(engine.faults(link), api::PeerFaults::default());

        // Two never arrived on the first stream, and one on the second: three
        // runs lost on one link, which is the number a person is shown.
        carried(link, one, 4);
        carried(link, two, 2);

        // And one that arrived after something later had already played, which
        // is counted apart because the answer to it is a jitter buffer and not
        // a look at the wire.
        carried(link, one, 3);

        assert_eq!(
            engine.faults(link),
            api::PeerFaults {
                lost: 3,
                late: 1,
                dropped: 0
            }
        );

        assert_eq!(
            engine.faults(link),
            api::PeerFaults::default(),
            "the same lost runs were counted twice"
        );

        // The link next door kept its own, and neither took the other's.
        carried(other, one, 9);

        assert_eq!(
            engine.faults(other),
            api::PeerFaults {
                lost: 8,
                late: 0,
                dropped: 0
            }
        );

        assert_eq!(engine.faults(link), api::PeerFaults::default());

        // What was actually played, which is every run that was not late: the
        // counting is beside the signal and does not stand in front of it.
        assert_eq!(drained(&mut rx).len(), 2);
    }

    /// **A run this machine had nowhere to put is a different fault**, counted
    /// apart from the two the network causes: the wire carried it perfectly and
    /// this desk was not draining its side.
    #[test]
    fn a_handover_that_filled_up_is_counted_apart() {
        let engine = Engine::default();
        let link = LinkId::next();
        let stream = StreamId::new(1);

        // Held rather than dropped, because dropping the reader is what closes
        // the handover; what this is about is a reader that is there and not
        // reading.
        let _rx = engine.open_inbound(theirs(link, stream));

        // Enough to fill whatever the handover holds and go on past it. Nothing
        // drains, so the ring backs up and the rest have nowhere to go.
        for seq in 1..=4096 {
            engine.carried(
                link,
                &peer::Frame {
                    stream,
                    mine: true,
                    seq,
                    messages: &[3, 0, 0x90, 60, 100],
                },
            );
        }

        let faults = engine.faults(link);

        assert!(
            faults.dropped > 0,
            "a handover that filled up said nothing about it"
        );

        assert_eq!(
            (faults.lost, faults.late),
            (0, 0),
            "this end's own backlog was reported as the network's fault"
        );
    }

    /// **A link that has closed leaves nothing behind it, in any of the eleven
    /// places it had something.**
    #[test]
    fn a_link_that_closed_left_nothing_behind() {
        let engine = Engine::default();
        let link = LinkId::next();
        let stream = StreamId::new(4);

        // Something in every per-link table this engine keeps. A stream the far
        // end offered, so `inbound`, `claimed` and `frames` fill; and one of
        // this end's own that sends, so `outbound`, `writing` and `own` do.
        engine.offered(
            link,
            CLOCK,
            &peer::Offers {
                offers: vec![peer::Offer {
                    stream,
                    name: "keys",
                    midi: true,
                    rate: 0,
                    frames: 0,
                    accepts: false,
                }],
            },
        );

        engine.open_own(
            Stream {
                link,
                offered: Offered::Here,
                stream: StreamId::new(1),
            },
            api::PortId::random(),
            false,
            0,
        );

        // Put in directly, because what sets it takes a whole `SharedState` and
        // what this test is about is the field rather than the road to it.
        engine
            .whose
            .lock()
            .insert(link, crate::network::remote::Whose::of(None, link));

        engine.authorise(link);
        engine.datagram_seen(link);
        engine.skipped(link, 3);
        let _bell = engine.bell(link);

        // Held, so that a table which is emptied only because its last reader
        // went is not mistaken for one `close` cleared.
        let _rx = engine.claim(theirs(link, stream));

        assert!(
            !engine.inbound.lock().is_empty(),
            "nothing was standing, so this asserts nothing"
        );

        engine.close(link);

        assert!(engine.inbound.lock().is_empty(), "inbound");
        assert!(engine.outbound.lock().is_empty(), "outbound");
        assert!(engine.claimed.lock().is_empty(), "claimed");
        assert!(engine.writing.lock().is_empty(), "writing");
        assert!(engine.own.lock().is_empty(), "own");
        assert!(engine.tokens.lock().is_empty(), "tokens");
        assert!(engine.seen.lock().is_empty(), "seen");
        assert!(engine.frames.lock().is_empty(), "frames");
        assert!(engine.whose.lock().is_empty(), "whose");
        assert!(engine.bells.lock().is_empty(), "bells");
        assert!(engine.skipped.lock().is_empty(), "skipped");
    }

    /// **A feed that skipped ahead is the same fault as a ring that filled
    /// up**, and lands in the same number: both are signal that arrived and was
    /// not played, and both mean this desk did not keep up.
    #[test]
    fn what_a_feed_skipped_is_counted_against_its_link() {
        let engine = Engine::default();
        let link = LinkId::next();
        let other = LinkId::next();

        // Nothing yet, and a desk that is keeping up says nothing rather than
        // saying zero.
        engine.skipped(link, 0);
        assert_eq!(engine.faults(link), api::PeerFaults::default());

        // Two feeds on one link, each having caught up once.
        engine.skipped(link, 3);
        engine.skipped(link, 2);
        engine.skipped(other, 7);

        assert_eq!(
            engine.faults(link),
            api::PeerFaults {
                lost: 0,
                late: 0,
                dropped: 5
            },
            "a link was told about a feed that was not its own"
        );

        assert_eq!(
            engine.faults(link),
            api::PeerFaults::default(),
            "the same skipped blocks were counted twice"
        );

        // The other link kept its own the whole time.
        assert_eq!(engine.faults(other).dropped, 7);
    }

    /// **A run that took the long way round is put back in place**, and only
    /// where somebody asked for it to be. The whole of what the jitter buffer
    /// buys, asserted through the engine rather than the buffer alone: what
    /// matters is that everything downstream sees the order the network would
    /// have delivered, and that nothing sees it twice.
    #[test]
    fn a_reordered_run_is_put_back_in_place() {
        let engine = Engine::default();
        let link = LinkId::next();
        let stream = StreamId::new(4);

        let mut rx = engine.open_inbound(theirs(link, stream));

        let carried = |seq: u64, note: u8| {
            engine.carried(
                link,
                &peer::Frame {
                    stream,
                    mine: true,
                    seq,
                    messages: &[3, 0, 0x90, note, 100],
                },
            );
        };

        // With no depth, which is what every link has until somebody asks: the
        // late one is older than what has played and is dropped, because
        // sounding it now would be a note in the wrong place.
        carried(1, 60);
        carried(3, 64);
        carried(2, 62);

        assert_eq!(
            drained(&mut rx),
            [vec![0x90, 60, 100], vec![0x90, 64, 100]],
            "a run arrived out of order and was played out of order"
        );

        // And with room to wait, the same three arrive as a chord in order.
        engine.set_jitter(4);

        let link = LinkId::next();
        let mut rx = engine.open_inbound(theirs(link, stream));

        let carried = |seq: u64, note: u8| {
            engine.carried(
                link,
                &peer::Frame {
                    stream,
                    mine: true,
                    seq,
                    messages: &[3, 0, 0x90, note, 100],
                },
            );
        };

        carried(1, 60);
        carried(3, 64);
        carried(2, 62);

        assert_eq!(
            drained(&mut rx),
            [
                vec![0x90, 60, 100],
                vec![0x90, 62, 100],
                vec![0x90, 64, 100]
            ]
        );
    }

    /// And what is being waited on when a link goes is delivered rather than
    /// dropped: those runs arrived, and losing them because the conversation
    /// ended a moment later would be losing signal to tidiness.
    #[test]
    fn what_a_closing_link_was_waiting_on_is_delivered() {
        let engine = Engine::default();
        engine.set_jitter(4);

        let link = LinkId::next();
        let stream = StreamId::new(4);

        let mut rx = engine.open_inbound(theirs(link, stream));

        // The second never comes, so the third waits.
        engine.carried(
            link,
            &peer::Frame {
                stream,
                mine: true,
                seq: 1,
                messages: &[3, 0, 0x90, 60, 100],
            },
        );

        engine.carried(
            link,
            &peer::Frame {
                stream,
                mine: true,
                seq: 3,
                messages: &[3, 0, 0x80, 60, 0],
            },
        );

        assert_eq!(drained(&mut rx), [vec![0x90, 60, 100]]);

        engine.close(link);

        // The note-off, which is exactly the message that must not be thrown
        // away: what it leaves behind is a note nobody stops.
        assert_eq!(drained(&mut rx), [vec![0x80, 60, 0]]);
    }

    /// One number, two pipes: both ends number from one, so "stream 3" is the
    /// sender's or the receiver's and those carry different things. The flag on the
    /// frame says which.
    #[test]
    fn one_number_is_two_pipes() {
        let engine = Engine::default();
        let link = LinkId::next();
        let three = StreamId::new(3);

        // What they offered, on three: something they send.
        engine.offered(
            link,
            CLOCK,
            &peer::Offers {
                offers: vec![peer::Offer {
                    stream: three,
                    name: "their keys",
                    midi: true,
                    rate: 0,
                    frames: 0,
                    accepts: false,
                }],
            },
        );

        // And what this end offered, on three as well: somewhere they can send.
        let ours = Stream {
            link,
            offered: Offered::Here,
            stream: three,
        };

        let mut mine = engine.open_inbound(ours);
        let mut theirs = engine.claim(theirs(link, three)).expect("their stream");

        // A run they said was *theirs* goes down the pipe they offered...
        engine.carried(
            link,
            &peer::Frame {
                stream: three,
                mine: true,
                seq: 1,
                messages: &[3, 0, 0x90, 60, 100],
            },
        );

        // ...and one they said was not goes down the one this end offered.
        engine.carried(
            link,
            &peer::Frame {
                stream: three,
                mine: false,
                seq: 1,
                messages: &[3, 0, 0xb0, 64, 127],
            },
        );

        assert_eq!(drained(&mut theirs), [vec![0x90, 60, 100]]);
        assert_eq!(drained(&mut mine), [vec![0xb0, 64, 127]]);
    }

    /// An offer this desk is not clocked for is refused: there is no resampler on
    /// this path, and a block of forty-eight thousand played at forty-four is the
    /// same audio a semitone flat.
    #[test]
    fn an_offer_this_desk_is_not_clocked_for_is_refused() {
        let engine = Engine::default();
        let link = LinkId::next();

        let shown = engine.offered(
            link,
            CLOCK,
            &peer::Offers {
                offers: vec![
                    peer::Offer {
                        stream: StreamId::new(1),
                        name: "keys",
                        midi: true,
                        rate: 0,
                        frames: 0,
                        accepts: false,
                    },
                    peer::Offer {
                        stream: StreamId::new(2),
                        name: "at ours",
                        midi: false,
                        rate: CLOCK.0,
                        frames: 512,
                        accepts: false,
                    },
                    peer::Offer {
                        stream: StreamId::new(3),
                        name: "at theirs",
                        midi: false,
                        rate: 44_100,
                        frames: 512,
                        accepts: false,
                    },
                ],
            },
        );

        assert_eq!(shown.len(), 2, "an offer at another rate was drawn");
        assert!(shown.iter().all(|shown| shown.name != "at theirs"));

        // **And the block, which is the same question about time rather than
        // about pitch.** Two graphs at one rate and different quanta is an
        // ordinary way to be set up, so this is a refusal that will happen.
        let shown = engine.offered(
            LinkId::next(),
            CLOCK,
            &peer::Offers {
                offers: vec![peer::Offer {
                    stream: StreamId::new(1),
                    name: "another block",
                    midi: false,
                    rate: CLOCK.0,
                    frames: CLOCK.1 * 2,
                    accepts: false,
                }],
            },
        );

        assert!(shown.is_empty(), "an offer at another block size was drawn");

        // And nothing was opened for it: a stream held for a port nobody drew is
        // one waiting for signal that will never be wired to anything.
        assert!(engine.claim(theirs(link, StreamId::new(3))).is_none());

        // A sequence has no rate, so it is never the one refused.
        assert!(engine.claim(theirs(link, StreamId::new(1))).is_some());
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
                rate: 0,
                frames: 0,
                accepts: false,
            }],
        };

        engine.offered(link, CLOCK, &offers);

        let at = crate::network::remote::port_of(
            crate::network::remote::Whose::of(None, link),
            StreamId::new(4),
        )
        .expect("an identifier");

        let Some(mut rx) = engine.claim(engine.stream_at(at).expect("a published stream")) else {
            panic!("nothing to claim at the port it was published as");
        };

        // And once: two readers would each get half the messages.
        assert!(
            engine
                .claim(engine.stream_at(at).expect("a published stream"))
                .is_none()
        );

        // What arrives on the link comes out of the end that was claimed, which
        // is the whole of what a claim is for.
        engine.carried(
            link,
            &peer::Frame {
                stream: StreamId::new(4),
                mine: true,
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
            CLOCK,
            &peer::Offers {
                offers: vec![peer::Offer {
                    stream: StreamId::new(4),
                    name: "keys",
                    midi: true,
                    rate: 0,
                    frames: 0,
                    accepts: false,
                }],
            },
        );

        let at = crate::network::remote::port_of(
            crate::network::remote::Whose::of(None, link),
            StreamId::new(4),
        )
        .expect("an identifier");

        let rx = engine
            .claim(engine.stream_at(at).expect("a published stream"))
            .expect("a stream to claim");
        engine.release(engine.stream_at(at).expect("a published stream"), rx);

        assert!(
            engine
                .claim(engine.stream_at(at).expect("a published stream"))
                .is_some()
        );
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
            CLOCK,
            &peer::Offers {
                offers: vec![peer::Offer {
                    stream: StreamId::new(4),
                    name: "keys",
                    midi: true,
                    rate: 0,
                    frames: 0,
                    accepts: false,
                }],
            },
        );

        let key = theirs(link, StreamId::new(4));
        let rx = engine.claim(key).expect("a stream to claim");

        engine.close(link);
        engine.release(key, rx);

        assert!(engine.claim(key).is_none());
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

        // The sender offered it, so its own table holds it under `Here` and the
        // receiver's under `There` — the two names for the one pipe, which is
        // exactly what the flag on the frame carries between them.
        let mut tx = sender.open_outbound(Stream {
            link: far,
            offered: Offered::Here,
            stream,
        });

        let mut rx = receiver.open_inbound(Stream {
            link: far,
            offered: Offered::There,
            stream,
        });

        assert!(tx.send(&[0x90, 60, 100]));
        assert!(tx.send(&[0x80, 60, 0]));

        let mut runs = super::Runs::default();
        sender.outgoing(far, &mut runs);

        assert_eq!(runs.iter().count(), 1, "one stream had something to say");

        for run in runs.iter() {
            receiver.carried(
                far,
                &peer::Frame {
                    stream: run.stream,
                    mine: run.mine,
                    seq: run.seq,
                    messages: &run.messages,
                },
            );
        }

        assert_eq!(drained(&mut rx), [vec![0x90, 60, 100], vec![0x80, 60, 0]]);

        // And a quiet wakeup says nothing at all.
        sender.outgoing(far, &mut runs);
        assert_eq!(runs.iter().count(), 0);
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
            CLOCK,
            &peer::Offers {
                offers: vec![
                    peer::Offer {
                        stream: one,
                        name: "keys",
                        midi: true,
                        rate: 0,
                        frames: 0,
                        accepts: false,
                    },
                    peer::Offer {
                        stream: two,
                        name: "vocal",
                        midi: false,
                        rate: 48_000,
                        frames: 512,
                        accepts: false,
                    },
                ],
            },
        );

        assert_eq!(shown.len(), 2);

        let mut first = engine
            .claim(theirs(link, one))
            .expect("stream one was offered");
        assert!(engine.claim(theirs(link, two)).is_some());

        // One reader, because two would each get half the messages.
        assert!(engine.claim(theirs(link, one)).is_none());

        // What arrives on a stream that is open reaches its reader.
        engine.carried(
            link,
            &peer::Frame {
                stream: one,
                mine: true,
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
            CLOCK,
            &peer::Offers {
                offers: vec![peer::Offer {
                    stream: one,
                    name: "keys",
                    midi: true,
                    rate: 0,
                    frames: 0,
                    accepts: false,
                }],
            },
        );

        engine.carried(
            link,
            &peer::Frame {
                stream: two,
                mine: true,
                seq: 1,
                messages: &[3, 0, 0x90, 60, 100],
            },
        );

        engine.carried(
            link,
            &peer::Frame {
                stream: one,
                mine: true,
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
                mine: true,
                seq: 1,
                messages: &[3, 0, 0x90, 60, 100],
            },
        );
    }

    /// **A peer's ports arrive in the patchbay and leave with the link.**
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
            None,
            "stage left",
            &peer::Offers {
                offers: vec![
                    peer::Offer {
                        stream: StreamId::new(1),
                        name: "keys",
                        midi: true,
                        rate: 0,
                        frames: 0,
                        accepts: false,
                    },
                    peer::Offer {
                        stream: StreamId::new(2),
                        name: "pads",
                        midi: true,
                        rate: 0,
                        frames: 0,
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
            None,
            "stage left",
            &peer::Offers {
                offers: vec![peer::Offer {
                    stream: StreamId::new(1),
                    name: "keys",
                    midi: true,
                    rate: 0,
                    frames: 0,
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

        let mut rx = engine.open_inbound(theirs(far, stream));
        let mut tx = engine.open_outbound(theirs(far, stream));

        assert!(tx.send(&[0xb0, 7, 64]));

        engine.close(far);

        // Nothing is offered for sending any more...
        let mut runs = super::Runs::default();
        engine.outgoing(far, &mut runs);
        assert_eq!(runs.iter().count(), 0);

        // ...and nothing arriving reaches a handover that is no longer claimed.
        engine.carried(
            far,
            &peer::Frame {
                stream,
                mine: true,
                seq: 1,
                messages: &[3, 0, 0x90, 60, 100],
            },
        );

        assert!(drained(&mut rx).is_empty());
    }
}
