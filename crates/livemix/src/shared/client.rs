use std::collections::VecDeque;
use std::future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};

use api::{
    BusId, ChainHost, ConfigKey, DcaId, DcaTarget, GlobalId, GraphLinkId, MeterLevels, PluginId,
    PortId, RecordingId, SampleTarget, SessionId, SnippetId, TrackId,
};
use musli_web::api::{AtomicChannelId, ChannelId};
use parking_lot::Mutex;
use tokio::sync::Notify;

use crate::Wake;

use super::spectra::{SpectraExchange, SpectraFrame};
use super::{SharedState, shared};

pub(super) enum ClientNotify {
    /// Asynchronous notification.
    Notify(Notify),
    /// Ring the audio thread's doorbell.
    Wake(Arc<Wake>),
}

impl ClientNotify {
    #[inline]
    pub(super) fn notify(&self) {
        match self {
            ClientNotify::Notify(notify) => notify.notify_one(),
            ClientNotify::Wake(wake) => {
                if let Err(error) = wake.signal() {
                    tracing::error!("Failed to notify client: {error}");
                }
            }
        }
    }
}

#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum ClientEvent {
    /// An application-level JSON configuration value changed.
    ConfigChanged(ConfigKey),
    /// An application-level JSON configuration value is gone.
    ConfigRemoved(ConfigKey),
    /// One of a session's application-level JSON settings is gone. Like
    /// [`ClientEvent::SessionSettingChanged`], only a client in that session has
    /// any use for it.
    SessionSettingRemoved(SessionId, ConfigKey),
    /// A session was created, or already existed.
    SessionUpdated(SessionId),
    /// One of a session's configuration values changed: its name or a colour.
    SessionConfigChanged(SessionId, ConfigKey),
    /// A session was removed. Clients in it are moved to the default session by
    /// whoever is holding them, which is the websocket layer.
    SessionRemoved(SessionId),
    /// One of a session's application-level JSON settings changed. Only a
    /// client that has joined that session has any use for it.
    SessionSettingChanged(SessionId, ConfigKey),
    /// A client joined or left a session, so the count beside each of them has
    /// moved. Carries nothing: the population is counted from the live client
    /// set rather than carried around as a tally.
    SessionPresenceChanged,
    /// Livemix started or stopped waiting to learn a MIDI mapping.
    ///
    /// Carries nothing: what is being learned is read back from shared state,
    /// for the reason the session population is counted rather than tallied —
    /// one place holds it, and an event saying *which* control would be a second
    /// copy to disagree with the first.
    MidiLearnChanged,
    /// Where a link to another livemix stands has moved.
    PeersChanged,
    /// Somebody pressed panic: every MIDI destination is to be told to stop.
    ///
    /// Carries nothing, and is deliberately not a *setting*. What it asks for is
    /// an act — say stop, now — with no state left behind for anything to
    /// disagree about afterwards, which is why nothing persists it and no event
    /// reports it back. See [`crate::mixer::panic_into`].
    MidiPanic,
    /// Move this client into a session and state everything it is showing.
    ///
    /// Like [`ClientEvent::ForceQuantum`], a command rather than a report, and
    /// the only one addressed to a single client: it is queued on whoever asked
    /// to join, never broadcast, because what a session is showing is only ever
    /// sent to the socket that is in it.
    JoinSession(SessionId),
    /// Run at this block size and rate now, taking whatever the machine wants
    /// for either with `None`.
    ///
    /// The one command among these events: everything else says what changed and
    /// leaves each observer to decide what that means, while this asks the audio
    /// backend — the only client that holds the audio stack open — to do
    /// something once. Nothing about it is persisted.
    ///
    /// **Only a shared graph can be asked this**, which is why it is a command at
    /// all. PipeWire's quantum belongs to every client at once, so it can drift
    /// away from what livemix wants and there has to be a way to shove it back. A
    /// backend that opens its own devices has nothing to shove: the size it
    /// opened them at *is* the size, and the stored setting is the only thing
    /// that decides it. So this is not unimplemented on WASAPI — there is nothing
    /// there for it to mean, and the button that sends it is disabled instead.
    #[cfg_attr(
        not(unix),
        allow(dead_code, reason = "only a shared graph can drift off a quantum")
    )]
    ForceQuantum {
        quantum: Option<u32>,
        /// **Written in the same pass as the quantum**, because each write
        /// re-drives every driver in the graph and Apply is one press: sent
        /// apart, they would be two re-drives with a moment in between where
        /// half of what was asked for is in force.
        rate: Option<u32>,
    },
    /// A port has been added.
    PortUpdated(PortId),
    /// One of a port's configuration values changed. Carried by key rather than
    /// as a variant per setting, so adding one adds nothing here.
    PortConfigChanged(PortId, ConfigKey),
    /// A port has been removed.
    PortRemoved(PortId),
    /// Ports have been reordered.
    PortsReordered,
    /// A bus has been added.
    BusUpdated(BusId),
    /// One of a bus's configuration values changed.
    BusConfigChanged(BusId, ConfigKey),
    /// A bus has been removed.
    BusRemoved(BusId),
    /// Buses have been reordered.
    BusesReordered,
    /// A DCA has been added or its fader has moved beyond a knob-rate change.
    DcaUpdated(DcaId),
    /// One of a DCA's configuration values changed.
    DcaConfigChanged(DcaId, ConfigKey),
    /// A DCA has been removed. Every strip it was riding goes back to its own
    /// fader, which is a change to those strips, so the audio backend rebuilds
    /// their DCA lists from this rather than from anything said about them.
    DcaRemoved(DcaId),
    /// DCAs have been reordered.
    DcasReordered,
    /// A strip was put under a DCA, or taken back out.
    DcaAssigned(DcaId, DcaTarget, bool),
    /// A source feeding a bus was added or changed.
    BusInputUpdated(BusId, PortId),
    /// A destination the bus mix is delivered to was added or changed.
    BusOutputUpdated(BusId, PortId),
    /// A direct out — an input port delivered straight to an output port, with
    /// no bus in between — was added or changed. The input is named first,
    /// which is the way the signal travels and the order the row is keyed in.
    PortOutputUpdated(PortId, PortId),
    /// A graph link has been added or updated. The port is named first, because
    /// a link is a keyed row *on* that port and persistence has to be able to
    /// name the row without looking the link up.
    GraphLinkUpdated(PortId, GraphLinkId),
    /// A graph link has been removed, likewise — and here the port cannot be
    /// looked up at all, since by the time this is drained the link is gone.
    GraphLinkRemoved(PortId, GraphLinkId),
    /// Somebody asked for one rule's links to be wired again.
    ///
    /// **Nothing about the rule changed**, so nothing is stored for this and
    /// nothing is broadcast: what it asks the audio backend to do is give up
    /// what it believes it already wired for this rule, so the next
    /// reconciliation asks the daemon for the links afresh. See
    /// [`api::ReapplyGraphLinkRequest`].
    ///
    /// The one graph-link event that does *not* name its port. The other two
    /// carry it because persistence has to name the keyed row the link is
    /// stored in without looking the link up, and there is no row to write for
    /// this one.
    #[cfg_attr(
        not(unix),
        allow(
            dead_code,
            reason = "which link was reapplied only matters where links are made one at a time"
        )
    )]
    GraphLinkReapplied(GraphLinkId),
    /// A node was seen in the graph, or what it says about itself changed.
    ///
    /// Carries the node rather than its id, unlike everything that names
    /// something livemix owns: there is no authoritative copy to look it up in
    /// afterwards, since by the time this is drained the graph may have moved
    /// on and the object may be gone.
    GraphNodeUpdated(api::GraphNode),
    /// A node left the graph. Every port of it has already been removed.
    GraphNodeRemoved(GlobalId),
    /// A port was seen in the graph, or what it says about itself changed.
    GraphPortUpdated(api::GraphPort),
    /// A port left the graph.
    GraphPortRemoved(GlobalId),
    /// The set of links somebody else made onto livemix's ports has changed.
    ForeignLinksChanged,
    /// The set of devices joined machines are sharing has changed.
    SharedDevicesChanged,
    /// A host's plugin chain changed structurally: a plugin added, moved,
    /// bypassed, or shifted between the pre-fader and post-fader chains.
    ///
    PluginsChanged(ChainHost),
    /// One setting changed. The key is parsed and normalized before it enters
    /// the queue.
    PluginSettingChanged {
        host: ChainHost,
        plugin_id: PluginId,
        key: crate::plugins::ConfigKey,
        value: api::Value,
    },
    /// One rendered analyzer view changed a normalized requirement.
    AnalyzerSettingChanged {
        client_id: usize,
        view_id: u32,
        target: Option<SampleTarget>,
        insertion: api::Insertion,
        key: crate::plugins::ConfigKey,
        value: api::Value,
    },
    /// A rendered analyzer disappeared or its client disconnected.
    AnalyzerViewRemoved { client_id: usize, view_id: u32 },
    /// A rendered view started, or moved, its watch on one plugin's outputs.
    ///
    /// What it asks of the audio thread is that those outputs be rendered, so
    /// the meter beside each of them reads what it is producing rather than the
    /// silence an uncomputed output honestly is. See
    /// [`api::SetPluginOutViewRequest`].
    PluginOutViewChanged {
        client_id: usize,
        view_id: u32,
        host: ChainHost,
        plugin_id: PluginId,
    },
    /// A plugin-output view disappeared or its client disconnected.
    PluginOutViewRemoved { client_id: usize, view_id: u32 },
    /// A plugin has been removed. Always followed by a `PluginsChanged` for the
    /// same host, so the deletion lands before the chain is re-stated.
    ///
    /// That ordering is the *broadcast* path's, which drains in arrival order.
    /// Persistence deliberately inverts it: it coalesces to one entry per
    /// identity and then writes every removal last, so a chain is restated while
    /// the rows it names are still there and the schema's cascade takes the
    /// plugin's settings with it. See `db::Pending`.
    PluginRemoved(ChainHost, PluginId),
    /// A plugin has been instantiated.
    ///
    /// Reported unattributed (see [`Inner::send`]), where every other change to
    /// a chain carries the channel that asked for it. Livemix names the plugin,
    /// so the client that asked for one cannot have put it into its own model,
    /// and reporting it back cannot be applied over the top of a newer edit: a
    /// plugin that did not exist a moment ago has nothing newer to lose.
    ///
    /// That is also why this is not simply a `PluginsChanged`: re-stating the
    /// whole chain to whoever asked *would* clobber a setting they have applied
    /// locally and not yet had confirmed.
    PluginAdded(ChainHost, PluginId),
    /// A recording track was added or changed.
    ///
    /// Covers the arm and the tap alike. Not the playback fader, which is
    /// knob-rate and rides the coalescing dirty flag like every other fader.
    TrackUpdated(TrackId),
    /// One of a track's configuration values changed.
    TrackConfigChanged(TrackId, ConfigKey),
    /// A track has been removed, and every take on it with it.
    ///
    /// No removal is reported for the snippets: the schema's cascade takes their
    /// rows, and a client keys them on the track. The *files* are not implied by
    /// this and are reaped separately; see `SharedState::snippet_files`.
    TrackRemoved(TrackId),
    /// Tracks have been reordered.
    TracksReordered,
    /// A take was started, grew, was moved, or was cut.
    ///
    /// One variant for all four because they are one identity being restated,
    /// which is what persistence coalesces on: a take that is written to, slid
    /// and cut inside one flush interval is one row either way.
    SnippetUpdated(SnippetId),
    /// A take is gone.
    ///
    /// Carries the track as well, because by the time this is drained the
    /// snippet is no longer in any track to be looked up from, and the reader
    /// has to know which lane to redraw. The same reason
    /// [`ClientEvent::GraphNodeUpdated`] carries its node.
    SnippetRemoved(TrackId, SnippetId),
    /// The history of take edits moved.
    ///
    /// **For persistence and nobody else.** A browser cannot act on the history
    /// — it can only ask it to step, and what a step does arrives as the
    /// ordinary events for whatever it changed — so this wakes the writer and is
    /// dropped by every other observer.
    HistoryChanged,
    /// A recording was started, named, or grew.
    ///
    /// One variant for all three for the reason the take's is one for four: it
    /// is one identity being restated, and persistence coalesces on the
    /// identity rather than on what happened to it.
    RecordingUpdated(RecordingId),
    /// A recording is gone, and so is its file.
    ///
    /// Only ever after the last take naming it went away; see
    /// `tracks::store::reap`.
    RecordingRemoved(RecordingId),
    /// The transport started, stopped or was seeked.
    ///
    /// Not where the playhead *is*, which moves sixty times a second and rides
    /// the meter frame instead. Nothing about this is persisted.
    TransportChanged,
}

#[derive(Default)]
pub(crate) struct ClientSampling {
    samples: Vec<(SampleTarget, MeterLevels)>,
}

pub(super) struct Inner {
    index: usize,
    // Weak reference to inner collection.
    shared: Arc<shared::Inner>,
    // How to notify the specific client.
    notify: ClientNotify,
    // Queue of client events, each with where the change that caused it came
    // from. See [`Inner::send`].
    queue: Mutex<VecDeque<(ChannelId, ClientEvent)>>,
    // The session this client is looking at, or `None` for a client that never
    // looks at anything: the audio backend and persistence both drain the same
    // queue but are in no session, which is what keeps them out of the count
    // beside each session in the picker.
    session: Mutex<Option<SessionId>>,
    // Set when control state (gain/mute/solo) changed and the client should
    // re-sync. This coalesces a burst of rapid updates (e.g. dragging a gain
    // knob) into a single wake-up and a single re-sync, instead of one queued
    // event and one round of locked work per update.
    state_dirty: AtomicBool,
    // Who asked for what the flag above stands for, exactly as a queued event
    // carries it (see [`Inner::send`]): the re-sync is a report of a change like
    // any other and has to be recognisable by whoever caused it.
    //
    // Two cells rather than one, because [`ChannelId::NONE`] is a *dirty* value
    // here (it is what a change livemix made itself is attributed to, and what
    // a burst more than one channel contributed to collapses to), so it cannot
    // also stand for having nothing to report. The flag is what says there is
    // something; this says whose. See [`Inner::mark_state_dirty`].
    state_origin: AtomicChannelId,
    // Input samples sent from the audio backend.
    sampling: Mutex<ClientSampling>,
    // Notification send when samples have been updated.
    samples_notify: Notify,
    // Double-buffered spectrum frames sampled from the audio backend's
    // per-target cells.
    spectra: SpectraExchange,
}

impl Inner {
    /// Send a client event, attributed to the channel whose request caused it.
    ///
    /// `origin` is [`ChannelId::NONE`] for anything livemix decided by itself
    /// (a port appearing in the graph, the audio backend reporting,
    /// persistence), and everyone hears those. A change a client asked for
    /// carries that client's channel, which is what lets the socket it came in
    /// on recognise its own work rather than every client having to tell its
    /// own changes apart by comparing values.
    #[inline]
    pub(crate) fn send(&self, origin: ChannelId, event: ClientEvent) {
        self.queue.lock().push_back((origin, event));
        self.notify.notify();
    }

    /// Mark the client's control state as dirty and wake it, attributed to the
    /// channel whose request caused it.
    ///
    /// Idempotent while already dirty: the wake-up only fires on the clean ->
    /// dirty transition, so a stream of updates collapses to a single pending
    /// notification. Safe because the producer stores the new state before
    /// marking and the consumer reads the latest state after clearing the flag
    /// (see [`Inner::take_state_dirty`]).
    ///
    /// What does *not* collapse is the attribution. A knob-rate re-sync restates
    /// gain, mute and solo whole, so a client that drops it as its own work must
    /// have caused every change in it: one more channel's move folded into the
    /// same burst makes the whole re-sync everybody's, and it goes out
    /// unattributed rather than being withheld from the one client that has to
    /// hear about it. That is the rare case (two hands on two browsers inside one
    /// drain); the common one is a single drag, which keeps its channel and is
    /// never echoed back at the surface it came from.
    ///
    /// The two cells are written in this order, and only this order: the channel
    /// is published *before* the flag that claims the burst, so a mark racing
    /// this one swaps out a settled channel rather than the empty one a take
    /// leaves behind. Only one caller can win the flag, and every caller that
    /// loses it collapses the pair unless it swapped out its own channel, so a
    /// burst two channels reached ends unattributed whichever order they
    /// arrived in. The collapse is only ever *towards* `NONE`, which is what
    /// makes a race conservative rather than wrong: the worst a lost one costs
    /// is a re-sync nobody drops.
    #[inline]
    pub(crate) fn mark_state_dirty(&self, origin: ChannelId) {
        let previous = self.state_origin.replace(origin, Ordering::AcqRel);
        let was_clean = !self.state_dirty.swap(true, Ordering::AcqRel);

        if !was_clean && previous != origin {
            self.state_origin.store(ChannelId::NONE, Ordering::Release);
        }

        if was_clean {
            self.notify.notify();
        }
    }

    /// Clear the control-state dirty flag, answering the channel the change is
    /// attributed to, or `None` when there was nothing to report.
    ///
    /// The flag is cleared first: a mark landing between the two is then carried
    /// by the next drain, where clearing the channel first could strand one
    /// whose flag had not yet been set.
    #[inline]
    pub(crate) fn take_state_dirty(&self) -> Option<ChannelId> {
        let dirty = self.state_dirty.swap(false, Ordering::AcqRel);
        let origin = self.state_origin.take(Ordering::AcqRel);
        dirty.then_some(origin)
    }

    /// The session this client is in, if it is in one.
    #[inline]
    pub(super) fn session(&self) -> Option<SessionId> {
        *self.session.lock()
    }

    /// Whether this client is the audio backend.
    ///
    /// The audio backend is the sole [`ClientNotify::Wake`] client; observer
    /// clients (web, persistence) use [`ClientNotify::Notify`].
    #[inline]
    pub(super) fn is_audio_backend(&self) -> bool {
        matches!(self.notify, ClientNotify::Wake(..))
    }

    /// Update samples.
    #[inline]
    pub(crate) fn update_samples<'s>(
        &self,
        samples: impl IntoIterator<Item = (&'s SampleTarget, MeterLevels)>,
    ) {
        let mut sampling = self.sampling.lock();

        sampling.samples.clear();

        sampling
            .samples
            .extend(samples.into_iter().map(|(id, sample)| (*id, sample)));

        self.samples_notify.notify_one();
    }

    /// Publish the latest spectrum frame and wake the client.
    ///
    /// Copies `source` into the client's private staging buffer and swaps it
    /// into the read slot; neither allocates after warmup.
    #[inline]
    pub(crate) fn publish_spectra(&self, source: &SpectraFrame) {
        self.spectra.publish(source);
    }
}

impl Drop for Inner {
    #[inline]
    fn drop(&mut self) {
        tracing::trace!(client.index = self.index, "Removing client");
        let joined = self.session.lock().take().is_some();
        self.shared.remove_client(self.index);

        // Leaving is the other half of joining: a client that goes away has to
        // stop being counted, and the picker everyone else is looking at says
        // so. Notified after the removal, so the count no longer sees us.
        // Attributed to nobody: a client that has gone is in no position to have
        // already applied this, and everyone still here needs it.
        if joined {
            self.shared
                .notify(ChannelId::NONE, ClientEvent::SessionPresenceChanged);
        }
    }
}

/// A shared client.
#[derive(Clone)]
pub struct SharedClient {
    inner: Arc<Inner>,
}

impl SharedClient {
    #[inline]
    pub(super) fn new(index: usize, shared: Arc<shared::Inner>, notify: ClientNotify) -> Self {
        Self {
            inner: Arc::new(Inner {
                index,
                shared,
                notify,
                queue: Mutex::new(VecDeque::new()),
                session: Mutex::new(None),
                state_dirty: AtomicBool::new(false),
                state_origin: AtomicChannelId::NONE,
                sampling: Mutex::new(ClientSampling::default()),
                samples_notify: Notify::new(),
                spectra: SpectraExchange::default(),
            }),
        }
    }

    /// Downgrade inner client.
    #[inline]
    pub(super) fn downgrade(&self) -> Weak<Inner> {
        Arc::downgrade(&self.inner)
    }

    /// Get a notification for when samples have been updated.
    #[inline]
    pub(crate) async fn samples_notified(&self) {
        self.inner.samples_notify.notified().await;
    }

    /// Collect output samples.
    #[inline]
    pub(crate) fn take_samples(&self, samples: &mut Vec<(SampleTarget, MeterLevels)>) {
        let mut sampling = self.inner.sampling.lock();
        samples.append(&mut sampling.samples);
    }

    /// Get a notification for when spectra have been updated.
    #[inline]
    pub(crate) async fn spectra_notified(&self) {
        self.inner.spectra.notified().await;
    }

    /// Take the latest spectrum frame into `out`, returning whether a fresh
    /// frame was available. Reuses `out`'s buffers, so it does not allocate.
    #[inline]
    pub(crate) fn take_spectra(&self, out: &mut SpectraFrame) -> bool {
        self.inner.spectra.take(out)
    }

    /// Initialize client with events.
    pub(crate) fn initialize(&self) {
        let shared = self.shared();

        let mut queue = self.inner.queue.lock();

        // A restate of what is already true rather than a report of a change, so
        // none of it is attributed to a client: whoever is connecting needs all
        // of it regardless of who last touched any of it.
        let mut push = |event| queue.push_back((ChannelId::NONE, event));

        for key in shared.config().lock().keys() {
            push(ClientEvent::ConfigChanged(*key));
        }

        // Every session is listed by every client, whichever one it is in: the
        // picker offers all of them. What a session is *showing* is not sent
        // here, only to whoever joins it.
        for (&session_id, session) in shared.sessions().lock().iter() {
            push(ClientEvent::SessionUpdated(session_id));

            for field in api::ConfigField::SESSION {
                if session.config(field).is_some() {
                    push(ClientEvent::SessionConfigChanged(session_id, field.key()));
                }
            }
        }

        push(ClientEvent::SessionPresenceChanged);

        // Ahead of the strips they ride, because a strip adopts the DCAs riding
        // it as it is created and snaps its fader to where that actually leaves
        // it. A DCA announced afterwards would leave every strip under it
        // sliding to its real level on the cycle after it appeared.
        for dca in shared.dcas().lock().values() {
            push(ClientEvent::DcaUpdated(dca.id));

            for field in api::ConfigField::DCA {
                if dca.config(field).is_some() {
                    push(ClientEvent::DcaConfigChanged(dca.id, field.key()));
                }
            }
        }

        for port in shared.ports().lock().values() {
            push(ClientEvent::PortUpdated(port.id));
        }

        // A pass of its own, after every port has been named: a direct out joins
        // two of them, and the destination is as likely to come later in the map
        // than the source as earlier.
        for port in shared.ports().lock().values() {
            for &to in port.outputs.keys() {
                push(ClientEvent::PortOutputUpdated(port.id, to));
            }
        }

        for bus in shared.buses().lock().values() {
            push(ClientEvent::BusUpdated(bus.id));

            for &port in bus.inputs.keys() {
                push(ClientEvent::BusInputUpdated(bus.id, port));
            }

            for &port in bus.outputs.keys() {
                push(ClientEvent::BusOutputUpdated(bus.id, port));
            }
        }

        // Membership comes after both ends of it exist. The audio backend does
        // not need these (a strip reads the DCAs riding it as it is created),
        // but a browser has nothing to draw the assignment against until it has
        // been told about the strip.
        for dca in shared.dcas().lock().values() {
            for &target in &dca.targets {
                push(ClientEvent::DcaAssigned(dca.id, target, true));
            }
        }

        for (&id, gl) in shared.graph_links().lock().iter() {
            push(ClientEvent::GraphLinkUpdated(gl.port, id));
        }

        // Nodes before ports, so a client is never handed a port belonging to
        // something it has not been told about.
        for node in shared.graph_nodes().lock().values() {
            push(ClientEvent::GraphNodeUpdated(node.clone()));
        }

        for port in shared.graph_ports().lock().values() {
            push(ClientEvent::GraphPortUpdated(port.clone()));
        }

        // After the ports, since a foreign link names one of each: a client is
        // told what a link lands on before it is told the link is there.
        if !shared.foreign_links().lock().is_empty() {
            push(ClientEvent::ForeignLinksChanged);
        }

        if !shared.shared_devices().lock().is_empty() {
            push(ClientEvent::SharedDevicesChanged);
        }

        // Existing chains need the same structural event as a newly changed
        // chain. In particular, a freshly connected web client starts with an
        // empty plugin store and can only populate it from these events.
        for &host in shared.plugins().lock().keys() {
            push(ClientEvent::PluginsChanged(host));
        }

        // After the strips, because a track names one: a client told about a
        // lane before the channel it taps would have nothing to draw the lane's
        // name and colour against, and the audio backend would resolve its
        // target to a strip it has not been given yet.
        //
        // The takes follow each track for the same reason, and the transport
        // last: it is the one thing here that is nobody's row, and a client that
        // learned the playhead was rolling before it had any lanes would draw a
        // moving ruler over an empty window.
        // The recordings before any of it, because a take names one: a client
        // told about a take whose recording it has never heard of has a take it
        // cannot draw and cannot play.
        for &recording_id in shared.recordings().lock().keys() {
            push(ClientEvent::RecordingUpdated(recording_id));
        }

        for track in shared.tracks().lock().values() {
            push(ClientEvent::TrackUpdated(track.id));

            for field in api::ConfigField::TRACK {
                if track.config(field).is_some() {
                    push(ClientEvent::TrackConfigChanged(track.id, field.key()));
                }
            }

            for &snippet_id in track.snippets.keys() {
                push(ClientEvent::SnippetUpdated(snippet_id));
            }
        }

        push(ClientEvent::TransportChanged);

        // Analyzer requirements are live rather than persisted, but a newly
        // attached audio backend still needs the complete current set before
        // it can apply later deltas correctly.
        for (&(client_id, view_id), view) in shared.analyzer_views().lock().iter() {
            for (key, value) in &view.settings {
                push(ClientEvent::AnalyzerSettingChanged {
                    client_id,
                    view_id,
                    target: view.target,
                    insertion: view.insertion,
                    key: *key,
                    value: value.clone(),
                });
            }
        }

        // The plugin-output views for the same reason: a fresh audio backend
        // has to know which outputs are being watched before it decides what to
        // render.
        for (&(client_id, view_id), &(host, plugin_id)) in shared.plugin_out_views().lock().iter() {
            push(ClientEvent::PluginOutViewChanged {
                client_id,
                view_id,
                host,
                plugin_id,
            });
        }
    }

    /// Get the next event for the client, and the channel whose request caused
    /// it. See [`Inner::send`].
    #[inline]
    pub(crate) fn next(&self) -> Option<(ChannelId, ClientEvent)> {
        self.inner.queue.lock().pop_front()
    }

    /// Clear the control-state (gain/mute/solo) dirty flag, signalling the
    /// client to re-sync current state.
    ///
    /// Answers the channel that asked for the change, so that the re-sync is
    /// reported like every other change: attributed to whoever caused it, and
    /// so recognisable as their own work rather than landing on their surface
    /// on top of a newer move. [`ChannelId::NONE`] for a change livemix made by
    /// itself, or one that more than one channel contributed to.
    #[inline]
    pub(crate) fn take_state_dirty(&self) -> Option<ChannelId> {
        self.inner.take_state_dirty()
    }

    /// Get the full shared state, for a change livemix is making by itself.
    ///
    /// Everything mutated through this is reported to every client, including
    /// this one. That is what the audio backend, persistence, and anything
    /// reacting to the graph want: nobody asked for it, so there is nobody to
    /// attribute it to.
    #[inline]
    pub(crate) fn shared(&self) -> SharedState<'_> {
        SharedState::new(&self.inner.shared, ChannelId::NONE)
    }

    /// Get the full shared state for acting on a request that arrived over
    /// `origin`.
    ///
    /// Everything mutated through it is reported with that channel attached, so
    /// the socket the request came in on can recognise the change as its own.
    #[inline]
    pub(crate) fn shared_from(&self, origin: ChannelId) -> SharedState<'_> {
        SharedState::new(&self.inner.shared, origin)
    }

    /// Get the index of the client.
    pub(crate) fn index(&self) -> usize {
        self.inner.index
    }

    /// The session this client is in, if it has joined one.
    #[inline]
    pub(crate) fn session(&self) -> Option<SessionId> {
        self.inner.session()
    }

    /// Queue an event for this client alone, as opposed to every client.
    ///
    /// Only a command addressed to one client belongs here; everything that
    /// merely reports a change goes through the shared state so that every
    /// client hears the same thing.
    ///
    /// Never attributed to a channel, however it came to be queued. This is not
    /// a report of a change that a client has already made for itself, it is
    /// something that client is waiting to be told, so it has to arrive.
    #[inline]
    pub(crate) fn send(&self, event: ClientEvent) {
        self.inner.send(ChannelId::NONE, event);
    }

    /// Join a session, reporting whether this moved the client.
    ///
    /// Only the count is published here; what the session is *showing* is sent
    /// by whoever joined it, which is the only place that knows which socket
    /// asked.
    pub(crate) fn join_session(&self, session_id: SessionId) -> bool {
        {
            let mut session = self.inner.session.lock();

            if *session == Some(session_id) {
                return false;
            }

            *session = Some(session_id);
        }

        self.shared().notify_session_presence();
        true
    }

    /// Return a future that can be awaited for notification.
    ///
    /// Note that if this client is not an asynchronous client, this will block
    /// forever.
    pub(crate) async fn notified(&self) {
        match &self.inner.notify {
            ClientNotify::Notify(notify) => notify.notified().await,
            ClientNotify::Wake(..) => future::pending().await,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::atomic::Ordering;

    use api::{
        ChainHost, Insertion, PluginId, PluginKind, PortId, SampleTarget, Sidechain, Value,
        ValueExt,
    };
    use musli_web::api::ChannelId;

    use super::ClientEvent;
    use crate::config::{Config, Plugin};
    use crate::shared::Shared;

    /// A knob-rate change is reported like every other change: attributed to
    /// whoever asked for it, so the surface that moved the control drops the
    /// re-sync instead of taking back a value the hand has already moved past.
    #[test]
    fn a_knob_rate_change_carries_the_channel_that_asked() {
        let config = Config::new();
        let bus_id = *config.buses.keys().next().unwrap();
        let shared = Shared::from_config(&config).unwrap();
        let client = shared.notify_client();
        let channel = ChannelId::from_u16(7);

        client.shared_from(channel).set_bus_balance(bus_id, 0.25);

        assert_eq!(client.take_state_dirty(), Some(channel));
        // Taking it leaves the client clean, so a drain that found nothing to
        // do does not restate the mix to everyone a second time.
        assert_eq!(client.take_state_dirty(), None);
    }

    /// A change livemix made by itself belongs to nobody, and everyone hears it.
    #[test]
    fn a_change_livemix_made_itself_is_unattributed() {
        let config = Config::new();
        let bus_id = *config.buses.keys().next().unwrap();
        let shared = Shared::from_config(&config).unwrap();
        let client = shared.notify_client();

        client.shared().set_bus_balance(bus_id, 0.25);

        assert_eq!(client.take_state_dirty(), Some(ChannelId::NONE));
    }

    /// The re-sync restates the mix whole, so one that two channels contributed
    /// to is nobody's to drop: attributing it to either would withhold the
    /// other's move from the one client that has to be told about it.
    #[test]
    fn two_channels_in_one_burst_leave_the_re_sync_unattributed() {
        let config = Config::new();
        let bus_id = *config.buses.keys().next().unwrap();
        let shared = Shared::from_config(&config).unwrap();
        let client = shared.notify_client();

        let first = ChannelId::from_u16(7);
        let second = ChannelId::from_u16(9);

        client.shared_from(first).set_bus_balance(bus_id, 0.25);
        // Still one hand: a burst from one channel keeps it, which is the whole
        // of a fader drag.
        client.shared_from(first).set_bus_balance(bus_id, 0.5);
        assert_eq!(
            client.inner.state_origin.load(Ordering::Acquire),
            first,
            "one channel's burst stays that channel's"
        );

        client.shared_from(second).set_bus_balance(bus_id, 0.75);

        assert_eq!(client.take_state_dirty(), Some(ChannelId::NONE));
    }

    #[test]
    fn initialize_announces_existing_plugin_chains_after_their_hosts() {
        let mut config = Config::new();
        let bus_id = *config.buses.keys().next().unwrap();
        let host = ChainHost::Bus { id: bus_id };

        config.plugins.insert(
            host,
            vec![Plugin {
                id: PluginId::random(),
                kind: PluginKind::Eq,
                insertion: Insertion::PreFader,
                order: 0,
                enabled: true,
                settings: BTreeMap::new(),
                sidechain: Sidechain::NONE,
                output: 0,
                in_chain: true,
                taps: Vec::new(),
            }],
        );

        let shared = Shared::from_config(&config).unwrap();
        let client = shared.notify_client();
        client.initialize();

        let events = std::iter::from_fn(|| client.next())
            .map(|(_, event)| event)
            .collect::<Vec<_>>();
        let bus = events
            .iter()
            .position(|event| matches!(event, ClientEvent::BusUpdated(id) if *id == bus_id))
            .unwrap();
        let plugins = events
            .iter()
            .position(|event| matches!(event, ClientEvent::PluginsChanged(h) if *h == host))
            .unwrap();

        assert!(bus < plugins);
    }

    #[test]
    fn initialize_replays_existing_analyzer_requirements() {
        let shared = Shared::from_config(&Config::new()).unwrap();
        let owner = shared.notify_client();
        let target = SampleTarget::Port { id: PortId::new(9) };
        owner.shared().set_analyzer_setting(
            owner.index(),
            7,
            Some(target),
            Insertion::PreFader,
            "bands",
            &Value::i64(96),
        );

        let observer = shared.notify_client();
        observer.initialize();

        assert!(std::iter::from_fn(|| observer.next()).any(|(_, event)| {
            matches!(
                event,
                ClientEvent::AnalyzerSettingChanged {
                    client_id,
                    view_id: 7,
                    target: Some(event_target),
                    insertion: Insertion::PreFader,
                    ref key,
                    ref value,
                } if client_id == owner.index()
                    && event_target == target
                    && key.matches("bands")
                    && value.as_i64() == Some(96)
            )
        }));
    }
}
