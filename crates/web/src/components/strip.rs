//! One strip of the mixing surface, and the whole of what one is.

use api::{
    BusId, ChainHost, ChannelMap, ControlStrip, ControlTarget, DcaId, DcaTarget, Direction,
    Insertion, PluginId, PluginKind, Polarity, PortId, Signal, Style, Transfer,
};
use wasm_bindgen::UnwrapThrowExt;
use yew::prelude::*;

use crate::Global;
use crate::components::{
    Block, Channel, ConfigTarget, Confirm, ControlAddress, Feeding, Landing, Meter, MixView,
    MixViewId, PeakReadout, PluginPicker, Readout, Rotary, SampleSource, Scale, Slider,
    StripControl, StripKey, TapSelect, channel_name, name_length, row,
};
use crate::gain;
use crate::knob::Knob;
use crate::l10n::{L10n, args};
use crate::state::{BusInput, Change, Fader, Listener};
use crate::ui::{
    Carry, ContextMenu, OpenWindows, Over, RoutingAxis, RoutingEnd, RoutingFilter, RoutingKind,
    RoutingSignal, RulesFilter, WindowKind,
};
use crate::wheel::Notch;

const MAX: u32 = gain::FADER_MAX;

/// One notch of the wheel on a fader: a two-hundredth of its travel, which is
/// about a fifth of a decibel over the region a fader is ridden in. This is the
/// notch every other control here is scaled against.
const NOTCH: Notch = Notch::new(5);

/// Which fader a strip is, which is the whole of what a strip is told.
// Ordered and hashed because a `ControlAddress` names one of these and is a key
// in its own right.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum StripTarget {
    Port(Direction, PortId),
    Send(BusId, PortId),
    Bus(BusId),
    Dca(DcaId),
    BusOut(BusId, PortId, Flow),
    Direct(PortId, PortId, Flow),
}

/// Which way along a route a strip is looking.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Flow {
    Sends,
    Receives,
}

impl StripTarget {
    /// The one name this strip has on the surface: what a view stores to hide
    /// it, what a drag carries, and what the bin removes.
    #[inline]
    pub(crate) fn key(self) -> StripKey {
        match self {
            StripTarget::Port(direction, id) => StripKey::Port(direction, id),
            // A send is drawn in the inputs' place, so it is the input's strip.
            StripTarget::Send(_, port) => StripKey::Port(Direction::Input, port),
            StripTarget::Bus(id) => StripKey::Bus(id),
            StripTarget::Dca(id) => StripKey::Dca(id),
            // A route is named after the strip at its far end; see [`Flow`].
            // Nothing on the surface hides or reorders a route, so this is only
            // ever read to say *which* strip it is about.
            StripTarget::BusOut(bus, port, flow) => match flow {
                Flow::Sends => StripKey::Port(Direction::Output, port),
                Flow::Receives => StripKey::Bus(bus),
            },
            StripTarget::Direct(from, to, flow) => match flow {
                Flow::Sends => StripKey::Port(Direction::Output, to),
                Flow::Receives => StripKey::Port(Direction::Input, from),
            },
        }
    }

    /// Whether this strip is a *route* between two others rather than a strip in
    /// its own right.
    #[inline]
    pub(crate) fn is_route(self) -> bool {
        matches!(self, StripTarget::BusOut(..) | StripTarget::Direct(..))
    }

    /// The fader this strip rides, as [`api::UpdateStateRequest`] names it, or
    /// `None` where it rides none.
    #[inline]
    pub(crate) fn control(self) -> Option<ControlTarget> {
        Some(self.strip().target())
    }

    /// The same answer as an *address*: which strip a control drawn on this one
    /// belongs to.
    #[inline]
    pub(crate) fn strip(self) -> ControlStrip {
        match self {
            StripTarget::Port(direction, id) => ControlStrip::Port {
                direction,
                port: id,
            },
            StripTarget::Send(bus, port) => ControlStrip::Send { bus, port },
            StripTarget::Bus(id) => ControlStrip::Bus { bus: id },
            StripTarget::Dca(id) => ControlStrip::Dca { dca: id },
            StripTarget::BusOut(..) | StripTarget::Direct(..) => match self.key() {
                StripKey::Port(direction, id) => ControlStrip::Port {
                    direction,
                    port: id,
                },
                StripKey::Bus(id) => ControlStrip::Bus { bus: id },
                StripKey::Dca(id) => ControlStrip::Dca { dca: id },
            },
        }
    }

    /// What the cog opens: what this strip *is*, as opposed to where its fader
    /// happens to be.
    #[inline]
    fn config(self) -> ConfigTarget {
        match self {
            StripTarget::Port(_, id) => ConfigTarget::Port(id),
            StripTarget::Send(bus, port) => ConfigTarget::BusInput(bus, port),
            StripTarget::Bus(id) => ConfigTarget::Bus(id),
            StripTarget::Dca(id) => ConfigTarget::Dca(id),
            StripTarget::BusOut(bus, port, flow) => match flow {
                Flow::Sends => ConfigTarget::Port(port),
                Flow::Receives => ConfigTarget::Bus(bus),
            },
            StripTarget::Direct(from, to, flow) => match flow {
                Flow::Sends => ConfigTarget::Port(to),
                Flow::Receives => ConfigTarget::Port(from),
            },
        }
    }

    /// Where the meter beside the fader reads its frames.
    #[inline]
    pub(crate) fn sample(self) -> SampleSource {
        match self {
            StripTarget::Port(_, id) => SampleSource::Port(id),
            StripTarget::Send(bus, port) => SampleSource::BusInput(bus, port),
            StripTarget::Bus(id) => SampleSource::Bus(id),
            // Nothing passes through a DCA, so there is nothing to read.
            StripTarget::Dca(_) => SampleSource::None,
            // A route has no signal of its own to meter, so what it reads is the
            // far end's — which is the strip it is named after, and the one a
            // reader is asking about.
            StripTarget::BusOut(bus, port, flow) => match flow {
                Flow::Sends => SampleSource::Port(port),
                Flow::Receives => SampleSource::Bus(bus),
            },
            StripTarget::Direct(from, to, flow) => match flow {
                Flow::Sends => SampleSource::Port(to),
                Flow::Receives => SampleSource::Port(from),
            },
        }
    }

    /// The chain this fader sits in the middle of, when it has one.
    #[inline]
    pub(crate) fn host(self) -> Option<ChainHost> {
        match self {
            StripTarget::Port(_, id) => Some(ChainHost::Port { id }),
            StripTarget::Bus(id) => Some(ChainHost::Bus { id }),
            StripTarget::Send(..)
            | StripTarget::Dca(_)
            | StripTarget::BusOut(..)
            | StripTarget::Direct(..) => None,
        }
    }

    /// What a recording track would tap, or `None` for a strip with nothing to
    /// record.
    pub(crate) fn track(self) -> Option<api::TrackTarget> {
        match self {
            StripTarget::Port(_, id) => Some(api::TrackTarget::Port { id }),
            StripTarget::Bus(id) => Some(api::TrackTarget::Bus { id }),
            StripTarget::Send(..)
            | StripTarget::Dca(_)
            | StripTarget::BusOut(..)
            | StripTarget::Direct(..) => None,
        }
    }

    /// **The port the traffic window can be attached to**, or `None` for a strip
    /// there is nothing to listen to on.
    ///
    /// An ear reads what *arrives*, so this is an input and never an output: an
    /// output carries what this desk is sending, which the desk already knows.
    /// And a MIDI channel, since what a watch shows is messages. A bus is
    /// neither - it is a mix inside the desk and has no end out in the graph for
    /// anything to arrive from.
    fn watchable(self, global: &Global) -> Option<PortId> {
        let id = match self {
            StripTarget::Port(Direction::Input, id) => id,
            StripTarget::Send(_, port) => port,
            StripTarget::Direct(from, _, Flow::Receives) => from,
            _ => return None,
        };

        let ports = global.ports().borrow();
        let port = ports.get(&id)?;

        (port.direction == Direction::Input && port.signal.is_midi()).then_some(id)
    }

    /// **The end of the desk this strip's routing presses pin**, or `None` for
    /// a strip with no wiring of its own to show. See [`Wired`].
    #[inline]
    pub(crate) fn wired(self) -> Option<Wired> {
        match self {
            StripTarget::Port(direction, id) => Some(Wired::Port(direction, id)),
            // A send is one port's way into one bus, and the end a hand is
            // asking about there is the port.
            StripTarget::Send(_, port) => Some(Wired::Port(Direction::Input, port)),
            StripTarget::Bus(id) => Some(Wired::Bus(id)),
            // Nothing passes through a DCA, so there is nothing wired.
            StripTarget::Dca(_) => None,
            // A route's wiring is the far end's, which is where everything else
            // about it already points.
            StripTarget::BusOut(bus, port, flow) => Some(match flow {
                Flow::Sends => Wired::Port(Direction::Output, port),
                Flow::Receives => Wired::Bus(bus),
            }),
            StripTarget::Direct(from, to, flow) => Some(match flow {
                Flow::Sends => Wired::Port(Direction::Output, to),
                Flow::Receives => Wired::Port(Direction::Input, from),
            }),
        }
    }

    /// The rules behind this strip's links, for the strips that have any.
    #[inline]
    fn rules(self) -> Option<WindowKind> {
        let port = match self {
            StripTarget::Port(_, id) => id,
            StripTarget::Send(_, port) => port,
            StripTarget::Bus(_)
            | StripTarget::Dca(_)
            | StripTarget::BusOut(..)
            | StripTarget::Direct(..) => return None,
        };

        Some(WindowKind::Rules(RulesFilter::port(port)))
    }

    /// What this strip has actually got stored, key by key.
    #[inline]
    fn raw(self) -> api::RawTarget {
        match self {
            StripTarget::Port(_, id) => api::RawTarget::Port { id },
            StripTarget::Send(bus, port) => api::RawTarget::Send { bus, port },
            StripTarget::Bus(id) => api::RawTarget::Bus { id },
            StripTarget::Dca(id) => api::RawTarget::Dca { id },
            StripTarget::BusOut(bus, port, _) => api::RawTarget::BusOutput { bus, port },
            StripTarget::Direct(from, to, _) => api::RawTarget::DirectOut { from, to },
        }
    }

    /// Whether a signal actually passes through this strip.
    #[inline]
    pub(crate) fn signal(self) -> bool {
        !matches!(self, StripTarget::Dca(_))
    }

    /// What kind of thing this strip is working, for the browser tests and for
    /// anything reading the page.
    #[inline]
    fn kind(self) -> &'static str {
        match self {
            StripTarget::Port(..) => "port",
            StripTarget::Send(..) => "bus-input",
            StripTarget::Bus(_) => "bus",
            StripTarget::Dca(_) => "dca",
            StripTarget::BusOut(..) => "bus-output",
            StripTarget::Direct(..) => "direct",
        }
    }
}

/// **One end of the desk a strip's routing presses pin**, which is a port on a
/// side of it or a bus. Everything else a strip can be - a send, a route, a DCA
/// - is either one of these seen from another angle or has no wiring at all.
///
/// The two questions are asked of the end and not of the strip, so a route
/// strip and the port it names open the same pair of windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Wired {
    Port(Direction, PortId),
    Bus(BusId),
}

impl Wired {
    /// **What the matrix shows when this end is asked where it is wired**, one
    /// axis at a time: the end pinned on `axis`, and opposite it only the kinds
    /// the model lets it meet.
    ///
    /// `axis` is the question rather than the thing: `To` is what feeds this
    /// end, `From` is what it feeds. The pairs come straight off `Crossing::of`.
    /// The machine feeds an input and an output feeds the machine, an input
    /// feeds buses and outputs, and a bus feeds outputs, so a press never opens
    /// a grid whose other side is nothing but voids.
    ///
    /// `signal` is the end's own, and narrows the machine to the half of it
    /// that could carry this: an audio port has no use for the MIDI devices.
    pub(crate) fn matrix(self, axis: RoutingAxis, signal: Signal) -> RoutingFilter {
        let ports = RoutingKind::Ports(Direction::Input);
        let outputs = RoutingKind::Ports(Direction::Output);
        let carried = RoutingSignal::of(signal);

        let (end, pinned, facing, carrying) = match (self, axis) {
            (Wired::Port(Direction::Input, id), RoutingAxis::To) => (
                RoutingEnd::port(id),
                ports,
                &[RoutingKind::Devices][..],
                Some(carried),
            ),
            (Wired::Port(Direction::Input, id), RoutingAxis::From) => (
                RoutingEnd::port(id),
                ports,
                &[RoutingKind::Buses, outputs][..],
                None,
            ),
            (Wired::Port(Direction::Output, id), RoutingAxis::To) => (
                RoutingEnd::port(id),
                outputs,
                &[ports, RoutingKind::Buses][..],
                None,
            ),
            (Wired::Port(Direction::Output, id), RoutingAxis::From) => (
                RoutingEnd::port(id),
                outputs,
                &[RoutingKind::Devices][..],
                Some(carried),
            ),
            (Wired::Bus(id), RoutingAxis::To) => {
                (RoutingEnd::Bus(id), RoutingKind::Buses, &[ports][..], None)
            }
            (Wired::Bus(id), RoutingAxis::From) => (
                RoutingEnd::Bus(id),
                RoutingKind::Buses,
                &[outputs][..],
                None,
            ),
        };

        RoutingFilter::wiring(axis, end, pinned, facing, carrying)
    }
}

pub(crate) enum Msg {
    PortsChanged(Change<PortId>),
    BusesChanged(Change<BusId>),
    DcasChanged(Change<DcaId>),
    PluginsChanged(Change<ChainHost>),
    MidiLearnChanged,
    SetL10n(L10n),
    SetMixView(MixView),
    SetOpenWindows(OpenWindows),
    SetCarry(Carry),
    SetInput(u32),
    SetTrim(i32),
    SetBalance(i32),
    SetPolarity(usize, bool),
    ToggleMute,
    ToggleSolo,
    ToggleAnalyze,
    ToggleRecord,
    SetMeter(Insertion),
    OpenConfig,
    OpenRoutes(RoutingAxis),
    ToggleWatch,
    OpenRules,
    OpenRaw,
    ShowRoutes(Flow),
    ToggleShown,
    ToggleLinked,
    TogglePlugins(Option<PluginId>),
    TogglePluginEnabled(PluginId),
    ChainDragStart(PluginId),
    ChainDragEnd,
    ChainHoverDrop(Over),
    ChainLeaveDrop(Insertion, u32),
    ChainDrop(Over),
    OpenAdd(Option<(Insertion, u32)>),
    Add(PluginKind),
    DragStart,
    DragEnd,
    DragOver,
    Drop,
    ArmRemove(bool),
    ConfirmRemove,
    OpenMenu(bool),
    ToggleMenu,
    SetSource(Insertion),
}

/// One effect of a strip's chain, as the strip itself shows it.
#[derive(Debug, Clone, PartialEq)]
struct ChainSlot {
    id: PluginId,
    kind: PluginKind,
    enabled: bool,
    post_fader: bool,
}

/// How a strip is taking part in drag-to-reorder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reorder {
    Idle,
    Source,
    Target,
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    pub(crate) target: StripTarget,
    pub(crate) view: MixViewId,
    #[prop_or_default]
    pub(crate) disabled: bool,
}

/// Everything a strip draws that it reads out of the model.
#[derive(PartialEq)]
struct Look {
    name: String,
    style: Style,
    feeds: Option<Feeds>,
    channels: usize,
    midi: bool,
    audio: bool,
    fader: Option<Fader>,
    analyze: bool,
    meter: Option<Insertion>,
    meter_effects: bool,
    source: Option<Insertion>,
    trim: Option<f32>,
    balance: Option<f32>,
    polarity: Option<Polarity>,
    record: Option<bool>,
    receives: Option<bool>,
    sends: Option<bool>,
    linked: Option<bool>,
    shown: Option<bool>,
    removable: bool,
    reorder: Option<Reorder>,
    editing: bool,
    plugins_open: bool,
    chain: Vec<ChainSlot>,
    enabled_plugins: usize,
}

/// The two ends of a send, in signal order.
#[derive(Debug, Clone, PartialEq)]
struct Feeds {
    from: String,
    into: String,
}

impl Look {
    /// Read the whole of what this strip draws, or `None` when the thing it
    /// draws is not there.
    fn of(
        global: &Global,
        windows: &OpenWindows,
        view: &MixView,
        id: MixViewId,
        target: StripTarget,
    ) -> Option<Self> {
        let editing = view.editing(id);
        let feeding = view.feeding(id);
        let key = target.key();

        // Which end of a send is the far one, read off the run it is drawn in. A
        // send is the one route whose direction is not carried in its target:
        // carrying the flow there would make `ControlAddress::Strip` two addresses
        // for one send. Readable off the section because a send names both of its
        // ends and every strip in a route section is built from that section's own
        // flow (`Mix::route_strips`).
        let flow = match target {
            StripTarget::Send(..) => feeding
                .and_then(Feeding::routes)
                .map_or(Flow::Receives, |(_, flow)| flow),
            _ => Flow::Receives,
        };

        // Whether a DCA on show rides this strip. Answered for a port and for a
        // bus, and for nothing else: a send is a route rather than a strip, and
        // a DCA does not ride itself.
        let ridden = |rides: DcaTarget| match feeding {
            Some(Feeding::Dca(dca_id)) if editing => Some(
                global
                    .dcas()
                    .borrow()
                    .get(&dca_id)
                    .is_some_and(|dca| dca.targets.contains(&rides)),
            ),
            _ => None,
        };

        let mut look = match target {
            StripTarget::Port(direction, port_id) => {
                let ports = global.ports().borrow();
                let port = ports.get(&port_id)?;

                // A MIDI strip is the audio one with everything taken away that has
                // no meaning for a sequence. Said as `None` in fields that already
                // have one rather than as a branch of its own, since some other
                // strip kind already lacks each of them.
                let midi = port.signal.is_midi();

                Look {
                    name: port.name.clone(),
                    style: port.style,
                    feeds: None,
                    channels: port.kind.channels(),
                    // The setting, not the signal: `Auto` is the signal, and `On` is a
                    // hand saying a channel carries messages livemix cannot see.
                    midi: port.midi.draws(port.signal),
                    // And the audio bar stays the signal's, which is why these are two
                    // flags rather than a choice.
                    audio: !midi,
                    // Kept even for MIDI: `fader` is the state, and the mute survives
                    // — muting a MIDI path closes it. What a MIDI strip does not draw
                    // is the widget, which is `look.midi`'s business.
                    fader: Some(port.fader),
                    // Nothing to transform, so nothing to analyse.
                    analyze: !midi && port.analyze,
                    // A tap point names where on a channel strip to read, and a
                    // MIDI strip has no strip: what arrives is what was handed
                    // over.
                    meter: (!midi).then_some(port.meter),
                    meter_effects: true,
                    // Only an input port is trimmed and only an input has anything
                    // ahead of its strip to correct. Neither is anything a sequence
                    // has.
                    trim: (!midi && matches!(direction, Direction::Input)).then_some(port.trim),
                    polarity: (!midi && matches!(direction, Direction::Input))
                        .then_some(port.polarity),
                    source: None,
                    // Only a stereo port has two sides to sit between, and a
                    // MIDI port is never stereo.
                    balance: port.kind.is_stereo().then_some(port.balance),
                    // Both directions: an output is as recordable as an input,
                    // which is what a track on the main mix is for. A take is a
                    // file of samples, so a MIDI strip has nothing to arm.
                    record: (!midi).then_some(port.record),
                    // An input port feeds buses and outputs; an output is fed by them.
                    // Neither has an answer on the other side, so that button is drawn
                    // unavailable rather than left out.
                    receives: Some(matches!(direction, Direction::Output)),
                    sends: Some(matches!(direction, Direction::Input)),
                    // An input drawn here is one in a DCA's assignments, since
                    // the section showing them is the section the inputs would
                    // be in. An output is never drawn there, so it never asks.
                    linked: match direction {
                        Direction::Input => ridden(DcaTarget::Port { id: port_id }),
                        Direction::Output => None,
                    },
                    shown: None,
                    removable: false,
                    reorder: None,
                    editing,
                    plugins_open: false,
                    chain: Vec::new(),
                    enabled_plugins: 0,
                }
            }
            StripTarget::Send(bus_id, port_id) => {
                let buses = global.buses().borrow();
                let bus = buses.get(&bus_id)?;
                let ports = global.ports().borrow();
                let from = ports.get(&port_id)?;

                // An unrouted send has no row of its own. It is drawn all the
                // same while the wiring is being changed, holding what the route
                // will be the moment the button beside it is pressed.
                let unrouted = BusInput::default();
                let send = bus.inputs.get(&port_id);
                let routed = send.is_some_and(|send| send.enabled);
                let state = send.unwrap_or(&unrouted);

                // Named after the end the run is not already about: the source port
                // among what a bus receives, the bus among what a port sends to.
                // See `flow` above.
                let (name, style) = match flow {
                    Flow::Receives => (from.name.clone(), from.style),
                    Flow::Sends => (bus.name.clone(), bus.style),
                };

                Look {
                    name,
                    style,
                    feeds: Some(Feeds {
                        from: from.name.clone(),
                        into: bus.name.clone(),
                    }),
                    // The send's own signal, which is the source's whichever end the
                    // strip is named after: the bus's width is where it is delivered,
                    // which the balance answers for.
                    channels: from.kind.channels(),
                    // The source's, for the reason the width is: a send carries
                    // what was tapped off the port.
                    midi: from.midi.draws(from.signal),
                    audio: !from.signal.is_midi(),
                    fader: Some(state.fader),
                    analyze: state.analyze,
                    meter: Some(state.meter),
                    // A send has no chain of its own for a tap to sit either
                    // side of, so it offers the two fader-relative points.
                    meter_effects: false,
                    // Where the send reads the *source* strip, which does have
                    // chains — so it is the four points rather than the two.
                    source: Some(state.insertion),
                    trim: None,
                    // A route is balanced between the channels it is delivered
                    // into, which is the bus, so it is the bus that has to have
                    // two sides.
                    balance: bus.kind.is_stereo().then_some(state.balance),
                    polarity: None,
                    // A send is a route rather than a strip, and the four points
                    // it could be tapped at are the source port's — which is
                    // already recordable, one section over. See `TrackTarget`.
                    record: None,
                    // A send is one route rather than a strip with routes: both
                    // of the strips it joins are already named, one on this
                    // strip and one at the head of the run it is in.
                    receives: None,
                    sends: None,
                    linked: editing.then_some(routed),
                    shown: None,
                    removable: false,
                    reorder: None,
                    editing,
                    plugins_open: false,
                    chain: Vec::new(),
                    enabled_plugins: 0,
                }
            }
            StripTarget::Bus(bus_id) => {
                let buses = global.buses().borrow();
                let bus = buses.get(&bus_id)?;

                Look {
                    name: bus.name.clone(),
                    style: bus.style,
                    feeds: None,
                    channels: bus.kind.channels(),
                    // What is routed cannot add to this: `Crossing::of` voids a pairing
                    // whose ends carry different signals, so a rule reading
                    // `bus.inputs` for a MIDI port is dead code that looks alive. See
                    // `routing::a_midi_source_and_an_audio_bus_do_not_join`.
                    midi: bus.midi.draws(bus.signal),
                    audio: !bus.signal.is_midi(),
                    fader: Some(bus.fader),
                    analyze: bus.analyze,
                    meter: Some(bus.meter),
                    meter_effects: true,
                    source: None,
                    trim: None,
                    // The bus balances the finished mix across its own channels.
                    balance: bus.kind.is_stereo().then_some(bus.balance),
                    polarity: None,
                    record: Some(bus.record),
                    // A bus is the one strip where both have an answer: the sends
                    // summed into it, and the outputs it is delivered to.
                    receives: Some(true),
                    sends: Some(true),
                    // A bus is the one strip that can never appear in the
                    // inputs section, so this is where its answer to a DCA on
                    // show goes.
                    linked: ridden(DcaTarget::Bus { id: bus_id }),
                    shown: None,
                    removable: false,
                    reorder: None,
                    editing,
                    plugins_open: false,
                    chain: Vec::new(),
                    enabled_plugins: 0,
                }
            }
            StripTarget::Dca(dca_id) => {
                let dcas = global.dcas().borrow();
                let dca = dcas.get(&dca_id)?;

                Look {
                    name: dca.name.clone(),
                    style: dca.style,
                    feeds: None,
                    channels: 1,
                    // A DCA carries no signal at all, so it is not MIDI in the
                    // sense that would draw a yellow bar; it has no bar.
                    midi: false,
                    audio: true,
                    fader: Some(dca.fader),
                    // Nothing passes through a DCA, so there is nothing to meter
                    // and no point to place a meter at.
                    analyze: false,
                    meter: None,
                    meter_effects: false,
                    source: None,
                    trim: None,
                    balance: None,
                    polarity: None,
                    // Nothing passes through a DCA, so there is nothing to
                    // capture.
                    record: None,
                    // Nothing flows through a DCA, so it has one reading where every
                    // other channel has two, and it is the receiving side. The other
                    // is drawn unavailable rather than left out.
                    receives: Some(true),
                    sends: Some(false),
                    linked: None,
                    shown: None,
                    removable: false,
                    reorder: None,
                    editing,
                    plugins_open: false,
                    chain: Vec::new(),
                    enabled_plugins: 0,
                }
            }
            // The two routes, which are one shape: a link named after the strip at
            // the far end, metered there, riding that strip's fader, and made or
            // broken by the one button it carries. The arms differ only in which
            // map the assignment is read out of.
            StripTarget::BusOut(bus_id, port_id, flow) => {
                let buses = global.buses().borrow();
                let bus = buses.get(&bus_id)?;
                let ports = global.ports().borrow();
                let to = ports.get(&port_id)?;

                let (name, style, channels, fader) = match flow {
                    Flow::Sends => (to.name.clone(), to.style, to.kind.channels(), to.fader),
                    Flow::Receives => (bus.name.clone(), bus.style, bus.kind.channels(), bus.fader),
                };

                // The bus's. Both ends carry the same signal, but the setting is one
                // strip's and not the route's, so this says which it reads.
                Look {
                    name,
                    style,
                    feeds: None,
                    channels,
                    midi: bus.midi.draws(bus.signal),
                    audio: !bus.signal.is_midi(),
                    // The far end's own, which is the level that actually rides
                    // this delivery; see [`StripTarget::control`].
                    fader: Some(fader),
                    analyze: false,
                    meter: None,
                    meter_effects: false,
                    // The one route with no tap: a destination is handed the finished
                    // mix, and the mixer overwrites the earlier points in place.
                    source: None,
                    trim: None,
                    balance: None,
                    polarity: None,
                    record: None,
                    // A route is not a strip with routes of its own; both of
                    // the strips it joins are already named, one on this strip
                    // and one at the head of the run it is in.
                    receives: None,
                    sends: None,
                    // A destination with no assignment is not routed, but is drawn all
                    // the same while the wiring is being changed.
                    linked: editing.then(|| {
                        !bus.output_delivery(to)
                            .is_empty(bus.kind.channels(), to.kind.channels())
                    }),
                    shown: None,
                    removable: false,
                    reorder: None,
                    editing,
                    plugins_open: false,
                    chain: Vec::new(),
                    enabled_plugins: 0,
                }
            }
            StripTarget::Direct(from_id, to_id, flow) => {
                let ports = global.ports().borrow();
                let from = ports.get(&from_id)?;
                let to = ports.get(&to_id)?;

                let far = match flow {
                    Flow::Sends => to,
                    Flow::Receives => from,
                };

                Look {
                    name: far.name.clone(),
                    style: far.style,
                    feeds: None,
                    channels: far.kind.channels(),
                    // The far end's setting; see the bus destination above,
                    // which is the same choice made for the same reason.
                    midi: far.midi.draws(far.signal),
                    audio: !far.signal.is_midi(),
                    // The far end's own; see [`StripTarget::control`]. Which fader that
                    // is depends on the side, and is what `deliver_direct` folds in.
                    fader: Some(far.fader),
                    analyze: false,
                    meter: None,
                    meter_effects: false,
                    // Where it reads the source strip, which is `from` whichever end
                    // this is read from: only the taking has a point to choose.
                    source: Some(from.direct_insertion(to_id)),
                    trim: None,
                    balance: None,
                    polarity: None,
                    record: None,
                    receives: None,
                    sends: None,
                    linked: editing.then(|| {
                        !from
                            .direct_delivery(to)
                            .is_empty(from.kind.channels(), to.kind.channels())
                    }),
                    shown: None,
                    removable: false,
                    reorder: None,
                    editing,
                    plugins_open: false,
                    chain: Vec::new(),
                    enabled_plugins: 0,
                }
            }
        };

        // What every strip answers the same way, said once rather than four times.
        // Neither is asked of a route: it is where it is, beside the strip whose
        // sends or receives are on show. A send read from its source's side counts
        // as one too — it is keyed on the very strip the section is about, so the
        // eye would hide it and the bin would take it off the desk.
        let route = target.is_route() || flow == Flow::Sends;

        look.shown = (!route).then(|| view.config(id).shows(key));
        look.removable = !route;

        look.reorder = (!route).then(|| {
            if view.dragging() == Some(key) {
                Reorder::Source
            } else if view.landing() == Some(Landing::Strip(key)) {
                Reorder::Target
            } else {
                Reorder::Idle
            }
        });

        if let Some(host) = target.host() {
            let plugins = global.plugins().borrow();

            look.plugins_open = windows.is_open(host);
            look.enabled_plugins = plugins.enabled_count(host);
            look.chain = plugins
                .chain(host)
                .iter()
                .map(|plugin| ChainSlot {
                    id: plugin.id,
                    kind: plugin.kind,
                    enabled: plugin.enabled,
                    post_fader: plugin.insertion.is_post_fader(),
                })
                .collect();
        }

        Some(look)
    }
}

pub(crate) struct Strip {
    global: Global,
    _global_handle: ContextHandle<Global>,
    view: MixView,
    _view_handle: ContextHandle<MixView>,
    windows: OpenWindows,
    _windows_handle: ContextHandle<OpenWindows>,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
    carry: Carry,
    _carry_handle: ContextHandle<Carry>,
    _ports: Listener<Change<PortId>>,
    _buses: Listener<Change<BusId>>,
    _dcas: Listener<Change<DcaId>>,
    _plugins: Listener<Change<ChainHost>>,
    _midi_learn: Listener<()>,
    look: Option<Look>,
    gain: Knob<u32>,
    chain_over: Option<Over>,
    chain_add: Option<(Insertion, u32)>,
    add_anchor: NodeRef,
    confirm_remove: bool,
    remove_anchor: NodeRef,
    menu_open: bool,
    menu_anchor: NodeRef,
    presses: Presses,
}

/// The presses a strip carries that do not depend on anything it draws.
struct Presses {
    set_gain: Callback<i32>,
    unary: Callback<MouseEvent>,
    trim: Callback<i32>,
    balance: Callback<i32>,
    link: Callback<MouseEvent>,
    shown: Callback<MouseEvent>,
    arm_remove: Callback<MouseEvent>,
    dismiss_remove: Callback<()>,
    confirm_remove: Callback<()>,
    config: Callback<MouseEvent>,
    routes_in: Callback<MouseEvent>,
    routes_out: Callback<MouseEvent>,
    watch: Callback<MouseEvent>,
    rules: Callback<MouseEvent>,
    raw: Callback<MouseEvent>,
    receives: Callback<MouseEvent>,
    sends: Callback<MouseEvent>,
    plugins: Callback<MouseEvent>,
    mute: Callback<MouseEvent>,
    solo: Callback<MouseEvent>,
    analyze: Callback<MouseEvent>,
    record: Callback<MouseEvent>,
    menu: Callback<MouseEvent>,
    close_menu: Callback<()>,
    set_meter: Callback<Insertion>,
    set_source: Callback<Insertion>,
    drag_start: Callback<DragEvent>,
    drag_end: Callback<DragEvent>,
    drag_over: Callback<DragEvent>,
    drop: Callback<DragEvent>,
    chain_drag_end: Callback<DragEvent>,
    add: Callback<PluginKind>,
    close_add: Callback<()>,
}

impl Presses {
    fn new(link: &html::Scope<Strip>) -> Self {
        Self {
            set_gain: link.callback(|value: i32| Msg::SetInput(value.max(0) as u32)),
            unary: link.callback(|_: MouseEvent| Msg::SetInput(gain::UNARY)),
            trim: link.callback(Msg::SetTrim),
            balance: link.callback(Msg::SetBalance),
            link: link.callback(|_: MouseEvent| Msg::ToggleLinked),
            shown: link.callback(|_: MouseEvent| Msg::ToggleShown),
            arm_remove: link.callback(|_: MouseEvent| Msg::ArmRemove(true)),
            dismiss_remove: link.callback(|()| Msg::ArmRemove(false)),
            confirm_remove: link.callback(|()| Msg::ConfirmRemove),
            config: link.callback(|_: MouseEvent| Msg::OpenConfig),
            routes_in: link.callback(|_: MouseEvent| Msg::OpenRoutes(RoutingAxis::To)),
            routes_out: link.callback(|_: MouseEvent| Msg::OpenRoutes(RoutingAxis::From)),
            watch: link.callback(|_: MouseEvent| Msg::ToggleWatch),
            rules: link.callback(|_: MouseEvent| Msg::OpenRules),
            raw: link.callback(|_: MouseEvent| Msg::OpenRaw),
            receives: link.callback(|_: MouseEvent| Msg::ShowRoutes(Flow::Receives)),
            sends: link.callback(|_: MouseEvent| Msg::ShowRoutes(Flow::Sends)),
            plugins: link.callback(|_: MouseEvent| Msg::TogglePlugins(None)),
            mute: link.callback(|_: MouseEvent| Msg::ToggleMute),
            solo: link.callback(|_: MouseEvent| Msg::ToggleSolo),
            analyze: link.callback(|_: MouseEvent| Msg::ToggleAnalyze),
            record: link.callback(|_: MouseEvent| Msg::ToggleRecord),
            menu: link.callback(|_: MouseEvent| Msg::ToggleMenu),
            close_menu: link.callback(|()| Msg::OpenMenu(false)),
            set_meter: link.callback(Msg::SetMeter),
            set_source: link.callback(Msg::SetSource),
            drag_start: link.callback(|e: DragEvent| {
                // A drag that carries nothing never starts in Firefox.
                if let Some(transfer) = e.data_transfer() {
                    transfer.set_effect_allowed("move");
                    _ = transfer.set_data("text/plain", "strip");
                }

                Msg::DragStart
            }),
            drag_end: link.callback(|_: DragEvent| Msg::DragEnd),
            drag_over: link.callback(|e: DragEvent| {
                // Without this the browser refuses the drop outright.
                e.prevent_default();

                if let Some(data) = e.data_transfer() {
                    data.set_drop_effect("move");
                }

                Msg::DragOver
            }),
            drop: link.callback(|e: DragEvent| {
                e.prevent_default();
                Msg::Drop
            }),
            chain_drag_end: link.callback(|_: DragEvent| Msg::ChainDragEnd),
            add: link.callback(Msg::Add),
            close_add: link.callback(|()| Msg::OpenAdd(None)),
        }
    }
}

impl Strip {
    /// Whether the traffic window is listening to this port.
    fn watched(&self, port: PortId) -> bool {
        self.global
            .configs()
            .borrow()
            .get(&api::MidiWatch::key(port))
            .and_then(api::MidiWatch::decode)
            .is_some()
    }

    /// **The matrix one of this strip's two routing presses opens**, or `None`
    /// where the strip has no wiring of its own. See [`Wired::matrix`].
    ///
    /// The signal is read off the end the press pins rather than off the strip:
    /// a route strip stands for a crossing and pins the far end, so its own
    /// look answers for the wrong thing.
    fn wiring(&self, target: StripTarget, axis: RoutingAxis) -> Option<WindowKind> {
        let wired = target.wired()?;

        let signal = match wired {
            Wired::Port(_, id) => self
                .global
                .ports()
                .borrow()
                .get(&id)
                .map(|port| port.signal),
            Wired::Bus(id) => self.global.buses().borrow().get(&id).map(|bus| bus.signal),
        };

        Some(WindowKind::Routing(
            wired.matrix(axis, signal.unwrap_or(Signal::Audio)),
        ))
    }

    /// Read what this strip draws again, reporting whether anything came out
    /// different.
    fn reread(&mut self, ctx: &Context<Self>) -> bool {
        let look = Look::of(
            &self.global,
            &self.windows,
            &self.view,
            ctx.props().view,
            ctx.props().target,
        );

        let moved = look
            .as_ref()
            .and_then(|look| look.fader)
            .is_some_and(|fader| {
                self.gain
                    .offer(gain::from_gain(fader.gain, gain::FADER_STEPS))
            });

        let changed = self.look != look;
        self.look = look;
        moved || changed
    }

    /// Whether a change naming one port is one this strip draws from.
    fn watches_port(&self, ctx: &Context<Self>, change: Change<PortId>) -> bool {
        let Change::One(id) = change else {
            return true;
        };

        match ctx.props().target {
            StripTarget::Port(_, port) | StripTarget::Send(_, port) => port == id,
            // A route is drawn from *both* of its ports: the far end names it and
            // meters it, and the near end is what decides whether it is there.
            StripTarget::BusOut(_, port, _) => port == id,
            StripTarget::Direct(from, to, _) => from == id || to == id,
            StripTarget::Bus(_) | StripTarget::Dca(_) => false,
        }
    }

    /// Whether a change naming one bus is. A send's own fader lives on the bus
    /// it feeds, so a send is told this way rather than through its source port.
    fn watches_bus(&self, ctx: &Context<Self>, change: Change<BusId>) -> bool {
        let Change::One(id) = change else {
            return true;
        };

        match ctx.props().target {
            StripTarget::Bus(bus) | StripTarget::Send(bus, _) | StripTarget::BusOut(bus, _, _) => {
                bus == id
            }
            StripTarget::Port(..) | StripTarget::Dca(_) | StripTarget::Direct(..) => false,
        }
    }

    /// Whether a change naming one DCA is. Every strip watches the DCA whose
    /// assignments are on show, because the link button on it is that DCA's
    /// answer about this strip.
    fn watches_dca(&self, ctx: &Context<Self>, change: Change<DcaId>) -> bool {
        let Change::One(id) = change else {
            return true;
        };

        if self.view.feeding(ctx.props().view) == Some(Feeding::Dca(id)) {
            return true;
        }

        matches!(ctx.props().target, StripTarget::Dca(dca) if dca == id)
    }

    /// Whether a change naming one chain is this strip's rail.
    fn watches_plugins(&self, ctx: &Context<Self>, change: Change<ChainHost>) -> bool {
        let Change::One(host) = change else {
            return true;
        };

        ctx.props().target.host() == Some(host)
    }

    /// Send this strip's fader, which carries gain, mute and solo together.
    fn update_state(&self, ctx: &Context<Self>, fader: Fader) {
        let Some(control) = ctx.props().target.control() else {
            return;
        };

        self.global
            .update_state(control, fader.gain, fader.mute, fader.solo);
    }
}

impl Component for Strip {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let link = ctx.link();

        let (global, _global_handle) = link
            .context::<Global>(Callback::noop())
            .expect_throw("missing global");

        let (view, _view_handle) = link
            .context(link.callback(Msg::SetMixView))
            .expect_throw("missing mix view");

        let (windows, _windows_handle) = link
            .context(link.callback(Msg::SetOpenWindows))
            .expect_throw("missing open windows");

        let (l10n, _l10n_handle) = link
            .context(link.callback(Msg::SetL10n))
            .expect_throw("missing l10n");

        let (carry, _carry_handle) = link
            .context(link.callback(Msg::SetCarry))
            .expect_throw("missing carry");

        // One subscription per part of the model a strip can draw from, checked
        // against this strip when the notification arrives: which matter depends on
        // the section it is drawn in.
        let _ports = global.on_ports(link.callback(Msg::PortsChanged));
        let _buses = global.on_buses(link.callback(Msg::BusesChanged));
        let _dcas = global.on_dcas(link.callback(Msg::DcasChanged));
        let _plugins = global.on_plugins(link.callback(Msg::PluginsChanged));
        let _midi_learn = global.on_midi_learn(link.callback(|()| Msg::MidiLearnChanged));

        let look = Look::of(
            &global,
            &windows,
            &view,
            ctx.props().view,
            ctx.props().target,
        );

        let initial = look
            .as_ref()
            .and_then(|look| look.fader)
            .map_or(0.0, |fader| fader.gain);

        Self {
            global,
            _global_handle,
            view,
            _view_handle,
            windows,
            _windows_handle,
            l10n,
            _l10n_handle,
            carry,
            _carry_handle,
            _ports,
            _buses,
            _dcas,
            _plugins,
            _midi_learn,
            look,
            gain: Knob::new(gain::from_gain(initial, gain::FADER_STEPS)),
            chain_over: None,
            chain_add: None,
            add_anchor: NodeRef::default(),
            confirm_remove: false,
            remove_anchor: NodeRef::default(),
            menu_open: false,
            menu_anchor: NodeRef::default(),
            presses: Presses::new(link),
        }
    }

    #[inline]
    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        let target = ctx.props().target;
        let view_id = ctx.props().view;

        match msg {
            // Nothing is read back unless the change is one of this strip's:
            // `reread` clones a name and walks a chain, and doing that on every
            // strip for every notice is what a fader drag cannot afford.
            Msg::PortsChanged(change) => self.watches_port(ctx, change) && self.reread(ctx),
            Msg::BusesChanged(change) => self.watches_bus(ctx, change) && self.reread(ctx),
            Msg::DcasChanged(change) => self.watches_dca(ctx, change) && self.reread(ctx),
            Msg::PluginsChanged(change) => self.watches_plugins(ctx, change) && self.reread(ctx),
            // Unconditionally and without rereading: what moved is not in the model
            // this strip compares against.
            Msg::MidiLearnChanged => true,
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
            Msg::SetMixView(view) => {
                self.view = view;
                self.reread(ctx)
            }
            Msg::SetOpenWindows(windows) => {
                self.windows = windows;
                self.reread(ctx)
            }
            Msg::SetCarry(carry) => {
                // A carry that has ended takes this rail's hover with it: the
                // gap was only ever marked because something was over it, and
                // `dragleave` does not fire on the rail a drop landed in.
                if !carry.is_carrying() {
                    self.chain_over = None;
                }

                self.carry = carry;
                true
            }
            Msg::SetInput(input) => {
                let input = input.min(MAX);

                if !self.gain.set(input) {
                    return false;
                }

                let Some(fader) = self.look.as_ref().and_then(|look| look.fader) else {
                    return false;
                };

                self.update_state(
                    ctx,
                    Fader {
                        gain: gain::to_gain(input, gain::FADER_STEPS),
                        ..fader
                    },
                );

                // The dB readout follows the fader rather than the server, so
                // it is redrawn here rather than when the change comes back.
                true
            }
            Msg::ToggleMute => {
                let Some(fader) = self.look.as_ref().and_then(|look| look.fader) else {
                    return false;
                };

                self.update_state(
                    ctx,
                    Fader {
                        mute: !fader.mute,
                        ..fader
                    },
                );

                false
            }
            Msg::ToggleSolo => {
                let Some(fader) = self.look.as_ref().and_then(|look| look.fader) else {
                    return false;
                };

                self.update_state(
                    ctx,
                    Fader {
                        solo: !fader.solo,
                        ..fader
                    },
                );

                false
            }
            Msg::SetTrim(knob) => {
                // The knob has already moved itself and holds its own position
                // until the server catches up, so there is nothing to redraw.
                if let StripTarget::Port(_, port_id) = target {
                    self.global.set_port_trim(
                        port_id,
                        gain::trim_to_gain(knob.clamp(gain::TRIM_MIN, gain::TRIM_MAX)),
                    );
                }

                false
            }
            Msg::SetBalance(knob) => {
                let balance = gain::balance_to_value(knob);

                match target {
                    StripTarget::Port(_, port_id) => self.global.set_port_balance(port_id, balance),
                    StripTarget::Send(bus_id, port) => {
                        self.global.set_bus_input_balance(bus_id, port, balance)
                    }
                    StripTarget::Bus(bus_id) => self.global.set_bus_balance(bus_id, balance),
                    // Neither has a knob to have been turned; see `Look::fader`.
                    StripTarget::Dca(_) | StripTarget::BusOut(..) | StripTarget::Direct(..) => {}
                }

                false
            }
            Msg::SetPolarity(channel, inverted) => {
                if let StripTarget::Port(_, port_id) = target {
                    self.global.set_port_polarity(port_id, channel, inverted);
                }

                false
            }
            Msg::ToggleAnalyze => {
                let Some(look) = &self.look else {
                    return false;
                };

                let analyze = !look.analyze;

                match target {
                    StripTarget::Port(_, port_id) => self.global.set_port_analyze(port_id, analyze),
                    StripTarget::Send(bus_id, port) => {
                        self.global.set_bus_input_analyze(bus_id, port, analyze)
                    }
                    StripTarget::Bus(bus_id) => self.global.set_bus_analyze(bus_id, analyze),
                    StripTarget::Dca(_) | StripTarget::BusOut(..) | StripTarget::Direct(..) => {}
                }

                false
            }
            Msg::ToggleRecord => {
                let Some(look) = &self.look else {
                    return false;
                };

                let Some(record) = look.record else {
                    return false;
                };

                // A send and a DCA have no `TrackTarget`, which is what
                // `look.record` being `None` already said; this is the same
                // answer read off the target rather than off the look.
                let Some(target) = target.track() else {
                    return false;
                };

                self.global.set_strip_record(target, !record);
                false
            }
            Msg::SetMeter(meter) => {
                match target {
                    StripTarget::Port(_, port_id) => self.global.set_port_meter(port_id, meter),
                    StripTarget::Send(bus_id, port) => {
                        self.global.set_bus_input_meter(bus_id, port, meter)
                    }
                    StripTarget::Bus(bus_id) => self.global.set_bus_meter(bus_id, meter),
                    StripTarget::Dca(_) | StripTarget::BusOut(..) | StripTarget::Direct(..) => {}
                }

                false
            }
            Msg::OpenConfig => {
                // The editor is a window of the surface, not a dialog put up
                // over it: one of them, aimed at whatever was last pressed, and
                // it stays where it was docked.
                self.windows.edit(target.config());

                // A press that opens a window takes the menu with it, the window
                // being behind it. The settings it holds leave it standing.
                self.menu_open = false;
                true
            }
            // **Attaching the traffic window to this channel, and letting go
            // again.** A watch is a row on the desk rather than something this
            // browser holds: what it opens is an ear, and an ear is the mixer's.
            // See `api::MidiWatch`.
            Msg::ToggleWatch => {
                let Some(port) = target.watchable(&self.global) else {
                    return false;
                };

                let key = api::MidiWatch::key(port);

                if self.watched(port) {
                    self.global.remove_config(key, api::MidiWatch::SCOPE);
                } else if let Some(payload) = api::MidiWatch.encode() {
                    self.global.set_config(key, payload, api::MidiWatch::SCOPE);

                    // Attached and then shown, which is the order a press that
                    // opens a window has everywhere else on the desk: the answer
                    // is what somebody asked for, not the fact of asking.
                    self.windows.show(WindowKind::MidiMonitor);
                }

                self.menu_open = false;
                true
            }
            Msg::OpenRoutes(axis) => {
                // Opens rather than toggles: pressing it on a different strip is
                // asking to see that strip's wiring, and a window already up on
                // another strip's is not an answer to that.
                if let Some(window) = self.wiring(target, axis) {
                    self.windows.show(window);
                }

                self.menu_open = false;
                true
            }
            // The other half of the same question, and the same press: what this
            // strip asks to be wired to, rather than what it is wired to now.
            Msg::OpenRules => {
                if let Some(window) = target.rules() {
                    self.windows.show(window);
                }

                self.menu_open = false;
                true
            }
            // And what livemix has actually written down about it, which is the
            // one of these that answers when the surface and the database appear
            // to disagree.
            Msg::OpenRaw => {
                self.windows.show(WindowKind::Raw(target.raw()));
                self.menu_open = false;
                true
            }
            // A mixer of its own beside the surface, rather than this mixer's inputs
            // section given over to it: a desk shows the sends and the inputs, and a
            // section handed back cannot be worked from either side. The view is
            // made first, since the window is named after it; see
            // `MixView::sends_view`.
            Msg::ShowRoutes(flow) => {
                // The side with no answer is drawn unavailable rather than left
                // out, and `pointer-events: none` is a fact about a pointer:
                // asked here as well, so a press arriving any other way is
                // refused rather than opening a run that cannot have anything in
                // it. See [`Look::receives`].
                let offered = match flow {
                    Flow::Receives => self.look.as_ref().and_then(|look| look.receives),
                    Flow::Sends => self.look.as_ref().and_then(|look| look.sends),
                };

                if offered != Some(true) {
                    return false;
                }

                let feeding = match target {
                    // A DCA has one reading and no direction: nothing flows
                    // through it, so what a press asks for is the strips it
                    // rides, whichever button asked.
                    StripTarget::Dca(dca_id) => Feeding::Dca(dca_id),
                    StripTarget::Port(..) | StripTarget::Bus(_) => {
                        Feeding::Routes(target.key(), flow)
                    }
                    // A route is not a strip with routes of its own; the
                    // buttons are not drawn on one.
                    StripTarget::Send(..) | StripTarget::BusOut(..) | StripTarget::Direct(..) => {
                        return false;
                    }
                };

                let view = self.view.sends_view(feeding);
                self.windows.show(WindowKind::Mix(view));
                self.menu_open = false;
                true
            }
            Msg::ToggleShown => {
                let Some(shown) = self.look.as_ref().and_then(|look| look.shown) else {
                    return false;
                };

                self.view.set_shown(view_id, target.key(), !shown);
                false
            }
            // A send's link makes or breaks the route at the natural fold:
            // made, that is what every unset route already means; broken, it is
            // the map that assigns nothing, which the route keeps rather than
            // falling back to routing everything again.
            Msg::ToggleLinked if matches!(target, StripTarget::Send(..)) => {
                let StripTarget::Send(bus_id, port) = target else {
                    return false;
                };

                let Some(linked) = self.look.as_ref().and_then(|look| look.linked) else {
                    return false;
                };

                let channels = if !linked {
                    ChannelMap::AUTO
                } else {
                    ChannelMap::NONE
                };

                self.global.set_bus_input_channels(bus_id, port, channels);
                false
            }
            // A route's link is the same gesture at the natural fold, on the
            // one thing it has: its channel map. Made, that is what an unset
            // map already means everywhere; broken, it is the map that assigns
            // nothing, which the route keeps rather than falling back to
            // delivering everything again.
            Msg::ToggleLinked if target.is_route() => {
                let Some(linked) = self.look.as_ref().and_then(|look| look.linked) else {
                    return false;
                };

                let channels = if !linked {
                    ChannelMap::AUTO
                } else {
                    ChannelMap::NONE
                };

                match target {
                    StripTarget::BusOut(bus_id, port, _) => {
                        self.global.set_bus_output_channels(bus_id, port, channels)
                    }
                    StripTarget::Direct(from, to, _) => {
                        self.global.set_port_output_channels(from, to, channels)
                    }
                    _ => return false,
                }

                false
            }
            // Every other link button is a DCA's, and the DCA it answers for is
            // the one whose assignments the section is showing.
            Msg::ToggleLinked => {
                let rides = match target {
                    StripTarget::Port(_, id) => DcaTarget::Port { id },
                    StripTarget::Bus(id) => DcaTarget::Bus { id },
                    StripTarget::Send(..)
                    | StripTarget::Dca(_)
                    | StripTarget::BusOut(..)
                    | StripTarget::Direct(..) => return false,
                };

                let Some(Feeding::Dca(dca_id)) = self.view.feeding(view_id) else {
                    return false;
                };

                let Some(linked) = self.look.as_ref().and_then(|look| look.linked) else {
                    return false;
                };

                self.global.assign_dca(dca_id, rides, !linked);
                false
            }
            Msg::TogglePlugins(focus) => {
                let Some(host) = target.host() else {
                    return false;
                };

                match focus {
                    Some(plugin_id) => self.windows.open_at(host, plugin_id),
                    None => self.windows.toggle(host),
                }

                false
            }
            Msg::TogglePluginEnabled(plugin_id) => {
                let Some(host) = target.host() else {
                    return false;
                };

                // Asked of the chain this strip last drew rather than of the
                // press, which carried the effect and nothing else.
                let Some(enabled) = self.look.as_ref().and_then(|look| {
                    look.chain
                        .iter()
                        .find(|slot| slot.id == plugin_id)
                        .map(|slot| slot.enabled)
                }) else {
                    return false;
                };

                self.global.set_plugin_enabled(host, plugin_id, !enabled);
                false
            }
            Msg::ChainDragStart(plugin_id) => {
                let Some(host) = target.host() else {
                    return false;
                };

                self.chain_over = None;
                self.carry.take_up(host, plugin_id);
                // The carry comes back as a context update, which is what
                // redraws this rail and every other.
                false
            }
            Msg::OpenAdd(gap) => {
                let gap = gap.map(|(insertion, position)| (insertion.to_chain(), position));

                if self.chain_add == gap {
                    return false;
                }

                self.chain_add = gap;
                true
            }
            Msg::Add(kind) => {
                let Some((insertion, position)) = self.chain_add.take() else {
                    return false;
                };

                if let Some(host) = target.host() {
                    self.global.add_plugin(host, kind, insertion, position);
                }

                true
            }
            Msg::ChainDragEnd => {
                // Fires whether the drag was dropped or abandoned, so it is
                // what puts the carry down in either case.
                self.chain_over = None;
                self.carry.put_down();
                false
            }
            Msg::ChainHoverDrop(over) => {
                if !self.carry.is_carrying() {
                    return false;
                }

                if self.chain_over == Some(over) {
                    return false;
                }

                self.chain_over = Some(over);
                true
            }
            Msg::ChainLeaveDrop(insertion, position) => {
                let left = self
                    .chain_over
                    .is_some_and(|over| over.is_at(insertion, position));

                if !left {
                    return false;
                }

                self.chain_over = None;
                true
            }
            Msg::ChainDrop(over) => {
                // A gap can be dropped on by a *strip* being dragged past it as
                // well, which is not a move of anything in any rail.
                let (Some(carried), Some(host)) = (self.carry.get(), target.host()) else {
                    return false;
                };

                self.chain_over = None;
                self.carry.put_down();

                self.global.place_plugin(
                    carried.from,
                    carried.plugin_id,
                    host,
                    over.insertion,
                    over.position,
                    over.transfer,
                );

                true
            }
            Msg::DragStart => {
                self.view.take_up(target.key());
                false
            }
            Msg::DragEnd => {
                self.view.put_down();
                false
            }
            Msg::DragOver => {
                self.view.drag_over(Landing::Strip(target.key()));
                false
            }
            Msg::Drop => {
                let key = target.key();

                // The server moves a strip by a signed number of places within
                // its own group, so a drop is the distance between where the
                // strip is and where the one under the pointer is.
                if let Some(source) = self.view.drop_on(Landing::Strip(key))
                    && let Some(delta) = source.distance_to(&self.global, key)
                {
                    source.reorder(&self.global, delta);
                }

                false
            }
            Msg::ArmRemove(armed) => {
                self.confirm_remove = armed;
                true
            }
            Msg::ConfirmRemove => {
                self.confirm_remove = false;
                target.key().remove(&self.global);
                true
            }
            Msg::OpenMenu(open) => {
                self.menu_open = open;
                true
            }
            Msg::ToggleMenu => {
                self.menu_open = !self.menu_open;
                true
            }
            // **Where a route reads is the route's, so which mutator it is
            // follows from which route this is.** A send names a bus and a
            // source; a direct out names two ports. Everything else has no tap
            // to move — a bus's destination takes the finished mix, and there is
            // nothing before it to read.
            Msg::SetSource(insertion) => {
                match target {
                    StripTarget::Send(bus_id, port) => {
                        self.global.set_bus_input_insertion(bus_id, port, insertion);
                    }
                    StripTarget::Direct(from, to, _) => {
                        self.global.set_port_output_insertion(from, to, insertion);
                    }
                    _ => return false,
                }

                false
            }
        }
    }

    #[inline]
    /// A strip pointed at something else is a different strip, so everything it
    /// draws is read again. Yew has already compared the properties, so getting
    /// here means one of the three actually moved.
    fn changed(&mut self, ctx: &Context<Self>, _: &Self::Properties) -> bool {
        self.reread(ctx);
        true
    }

    #[inline]
    fn view(&self, ctx: &Context<Self>) -> Html {
        let Some(look) = &self.look else {
            return Html::default();
        };

        let link = ctx.link();
        let target = ctx.props().target;
        let signal = target.signal();

        // Every press that is the same press whatever this strip is showing was
        // made when the strip was; see [`Presses`]. What is left in here is the
        // presses that name something in a run.
        let presses = &self.presses;

        // Whether this view draws the strip at all, and whether the strip is
        // wired to whatever the mixer is showing the sends of. Both are about
        // the surface rather than the sound, so both sit above the name with the
        // removal button.
        let link_row = look.linked.map(|linked| {
            Block::new(
                "link",
                "strip-link",
                self.l10n.text(if linked {
                    "strip-unlink-hint"
                } else {
                    "strip-link-hint"
                }),
            )
            .icon(if linked { "link" } else { "plus" })
            .pressed(linked)
            .onclick(presses.link.clone())
        });

        // Whether this view draws the strip at all. **In the menu, not on the
        // strip**: it is a decision about the arrangement, made once and left,
        // and the column is for what a hand goes to while a mix is running.
        let visibility = look.shown.map(|shown| {
            MenuRow::new(
                "strip-shown",
                if shown { "eye" } else { "eye-slash" },
                self.l10n.text(if shown {
                    "strip-hide-hint"
                } else {
                    "strip-show-hint"
                }),
                self.l10n.text("strip-shown-name"),
                presses.shown.clone(),
            )
            .active(shown)
            // The eye carries the warning colour rather than the row being
            // tinted, or the row reads as the thing that is wrong.
            .extra((!shown).then_some("strip-hidden"))
            .render()
        });

        // Taking the strip off the desk. Last in the menu and on its own, being the
        // one press here that cannot be undone by pressing it again; the prompt
        // says what it costs (see [`Confirm`]). Not behind the edit lock — the
        // prompt is the guard; see [`Look::removable`].
        let remove = look.removable.then(|| {
            MenuRow::new(
                "strip-remove",
                "trash",
                self.l10n
                    .msg("strip-remove-hint", &args([("name", look.name.as_str())])),
                self.l10n.text("strip-remove"),
                presses.arm_remove.clone(),
            )
            .active(self.confirm_remove)
            .danger()
            .anchor(self.remove_anchor.clone())
            .render()
        });

        // What the strip is and where it is wired: both open a window about this
        // strip, so they are drawn together. Both carry their name, the menu having
        // room the strip's one-control-wide rail has not. Each wears the icon of
        // the window it opens.
        let config = MenuRow::new(
            "config",
            "adjustments-vertical",
            self.l10n.text("strip-config"),
            self.l10n.text("strip-config-name"),
            presses.config.clone(),
        )
        .render();

        // **Two presses and not one, because "where is this wired" is two
        // questions** - what feeds this end and what it feeds - and the matrix
        // answers them on opposite axes. One press opened the grid with the
        // strip pinned on whichever axis it happened to stand on, leaving the
        // other question to be asked by hand.
        //
        // They wear the arrows a controller's own two presses wear, in the same
        // order: what arrives, then what leaves. The rows under them open a
        // mixer of the same two sides rather than the wiring, which is the
        // question these cannot answer - what feeds an input is out in the
        // graph, and only the matrix draws that.
        let wiring = |axis: RoutingAxis| {
            let (test, icon, hint, name) = match axis {
                RoutingAxis::To => (
                    "routes-in",
                    "arrow-right-end-on-rectangle",
                    "strip-routes-in",
                    "strip-routes-in-name",
                ),
                RoutingAxis::From => (
                    "routes-out",
                    "arrow-right-start-on-rectangle",
                    "strip-routes-out",
                    "strip-routes-out-name",
                ),
            };

            self.wiring(target, axis).map(|_| {
                MenuRow::new(
                    test,
                    icon,
                    self.l10n.text(hint),
                    self.l10n.text(name),
                    match axis {
                        RoutingAxis::To => presses.routes_in.clone(),
                        RoutingAxis::From => presses.routes_out.clone(),
                    },
                )
                .render()
            })
        };

        let routes_in = wiring(RoutingAxis::To);
        let routes_out = wiring(RoutingAxis::From);

        // **What this channel is sending, in the traffic window.** Only where
        // there is something to listen to (see `watchable`), and it says which
        // way it goes: attached, it offers to let go, and the row is lit the way
        // every other sticky state on this desk is.
        //
        // It wears the window it opens, which is the rule the openers above
        // keep. What it does before opening is write the watch that makes the
        // window able to show anything at all.
        let watch = target.watchable(&self.global).map(|port| {
            let watched = self.watched(port);

            MenuRow::new(
                "watch-midi",
                WindowKind::MidiMonitor.icon(),
                self.l10n.text(match watched {
                    true => "strip-watch-midi-off",
                    false => "strip-watch-midi-on",
                }),
                self.l10n.text("strip-watch-midi-name"),
                presses.watch.clone(),
            )
            .active(watched)
            .render()
        });

        // And the rules behind those links, under the button that shows the links:
        // what a port is wired to now, and what it asks to be wired to. A rule
        // outlives the device it names, so the case that most wants this is the one
        // where the matrix has nothing to show.
        let rules = target.rules().map(|window| {
            MenuRow::new(
                "rules",
                window.icon(),
                self.l10n.text("strip-rules"),
                self.l10n.text("strip-rules-name"),
                presses.rules.clone(),
            )
            .render()
        });

        // And what livemix has written down about it: the rows the three above are
        // stored as, for when the surface and the database appear to disagree.
        let raw = {
            let window = WindowKind::Raw(target.raw());

            MenuRow::new(
                "raw",
                window.icon(),
                self.l10n.text("strip-raw"),
                self.l10n.text("strip-raw-name"),
                presses.raw.clone(),
            )
            .render()
        };

        // What is on the other end of this strip, either way: the same press twice,
        // opened into a mixer of its own, with the arrows reading the way the
        // signal travels. Every channel strip carries both and the side with no
        // answer is unavailable rather than left out (see [`Look::receives`]), each
        // saying in its hint what it would open or why it cannot.
        let receives = look.receives.map(|enabled| {
            let title = self.l10n.text(match (target, enabled) {
                (StripTarget::Dca(_), _) => "strip-rides-show",
                (_, true) => "strip-receives-show",
                (_, false) => "strip-receives-none",
            });

            let name = self.l10n.text(match target {
                StripTarget::Dca(_) => "strip-rides-name",
                _ => "strip-receives-name",
            });

            MenuRow::new(
                "receives",
                "arrow-right-end-on-rectangle",
                title,
                name,
                presses.receives.clone(),
            )
            .disabled(!enabled)
            .render()
        });

        let sends = look.sends.map(|enabled| {
            let title = self.l10n.text(match (target, enabled) {
                (_, true) => "strip-sends-show",
                (StripTarget::Dca(_), false) => "strip-sends-none-dca",
                (_, false) => "strip-sends-none",
            });

            MenuRow::new(
                "sends",
                "arrow-right-start-on-rectangle",
                title,
                self.l10n.text("strip-sends-name"),
                presses.sends.clone(),
            )
            .disabled(!enabled)
            .render()
        });

        // A fader with no chain host has no inserts to open, and nor has a MIDI
        // strip: every effect livemix has runs over samples.
        let plugins = target.host().filter(|_| !look.midi).map(|_| {
            let count = look.enabled_plugins;

            Block::new(
                "plugins",
                "plugins",
                self.l10n.msg("strip-fx", &args([("count", count)])),
            )
            .body(html! {
                <>
                    <span>{"FX"}</span>
                    <span class="plugin-count">{count}</span>
                </>
            })
            .pressed(look.plugins_open)
            .onclick(presses.plugins.clone())
        });

        // Mute and solo are read as a pair, so they sit as one, initialled. Each
        // says which control it is, which is what makes it addressable; see
        // `components::ControlMenu`. Both go with the fader, hence the `Option`;
        // see [`Look::fader`]. A MIDI strip keeps the mute and loses the solo:
        // muting closes the path, where there is nothing to listen to.
        let midi_switches = look.midi.then(|| {
            [Block::new("mute", "mute", self.l10n.text("strip-mute"))
                .body(html! { { self.l10n.text("strip-mute-label") } })
                .pressed(look.fader.is_some_and(|f| f.mute))
                .address(
                    ControlAddress::Strip {
                        strip: target.strip(),
                        control: StripControl::Mute,
                    },
                    &self.global,
                )
                .onclick(presses.mute.clone())]
        });

        let switches = look.fader.filter(|_| !look.midi).map(|fader| {
            let mute = Block::new("mute", "mute", self.l10n.text("strip-mute"))
                .body(html! { { self.l10n.text("strip-mute-label") } })
                .pressed(fader.mute)
                .address(
                    ControlAddress::Strip {
                        strip: target.strip(),
                        control: StripControl::Mute,
                    },
                    &self.global,
                )
                .onclick(presses.mute.clone());

            let solo = Block::new("solo", "solo", self.l10n.text("strip-solo"))
                .body(html! { { self.l10n.text("strip-solo-label") } })
                .pressed(fader.solo)
                .address(
                    ControlAddress::Strip {
                        strip: target.strip(),
                        control: StripControl::Solo,
                    },
                    &self.global,
                )
                .onclick(presses.solo.clone());

            [mute, solo]
        });

        // Arming, on a row of its own under mute and solo: a row divides its line
        // equally, so a third button on theirs would cost each of them a third of a
        // strip sixty-four pixels wide. It is also not one of the pair — the one
        // switch here whose consequence is a file rather than a sound.
        let record = look.record.map(|record| {
            Block::new("record", "record", self.l10n.text("strip-record"))
                // The record circle, not a letter: a picture among two letters reads
                // as a different kind of control. A control surface already draws it
                // this way (`control.rs`), and the cell and the button are one
                // control.
                .icon("record-circle")
                .pressed(record)
                .address(
                    ControlAddress::Strip {
                        strip: target.strip(),
                        control: StripControl::Record,
                    },
                    &self.global,
                )
                .onclick(presses.record.clone())
        });

        // The analyzer reads what the meter beside the fader reads, so its toggle
        // sits under them. A strip nothing passes through keeps it unpressable, as
        // the meter is kept.
        let analyze = {
            let block = Block::new("analyze", "analyze", self.l10n.text("strip-analyze"))
                .icon("chart-bar")
                .pressed(look.analyze && signal)
                .address(
                    ControlAddress::Strip {
                        strip: target.strip(),
                        control: StripControl::Analyze,
                    },
                    &self.global,
                )
                .unavailable(!signal);

            if signal {
                block.onclick(presses.analyze.clone())
            } else {
                block
            }
        };

        // Where the meter and the analyzer read. A strip with nothing passing
        // through has no point to place, so the row is absent rather than inert.
        // `TapSelect` because the menu has room for the point's name beside its
        // picture; it carries the strip's address, so a surface can still take the
        // tap for its own.
        let meter = look.meter.map(|meter| {
            html! {
                <TapSelect
                    current={meter}
                    effects={look.meter_effects}
                    prompt={self.l10n.text("strip-meter-tap-title")}
                    help={self.l10n.text(if look.meter_effects {
                        "config-meter-hint-effects"
                    } else {
                        "config-meter-hint"
                    })}
                    address={ControlAddress::Strip { strip: target.strip(), control: StripControl::Tap }}
                    test="meter-tap"
                    onchange={presses.set_meter.clone()} />
            }
        });

        // Where the route itself reads, which is a different question from the one
        // above: that is where this strip's level is read, this is which of the
        // source strip's four points travels. Same widget and menu, being the same
        // four points. Always the four, since a route reads a strip. Only a route
        // with a choice has one — a bus's destination is handed the finished mix.
        let source = look.source.map(|source| {
            html! {
                <TapSelect
                    current={source}
                    prompt={self.l10n.text("strip-source-tap-title")}
                    help={self.l10n.text("strip-source-tap-hint")}
                    test="source-tap"
                    onchange={presses.set_source.clone()} />
            }
        });

        // A route's two taps stand on its own rail, not only behind its menu: where
        // a route reads decides what actually travels, and the symptom of getting
        // it wrong is a bus that is silent while the strip's own meter moves. Both
        // of them, since side by side is what says they are different questions.
        let rail_taps = look.source.map(|source| {
            let meter = look.meter.map(|meter| {
                html! {
                    <TapSelect
                        current={meter}
                        effects={look.meter_effects}
                        prompt={self.l10n.text("strip-meter-tap-title")}
                        help={self.l10n.text(if look.meter_effects {
                            "config-meter-hint-effects"
                        } else {
                            "config-meter-hint"
                        })}
                        address={ControlAddress::Strip { strip: target.strip(), control: StripControl::Tap }}
                        purpose="meter-tap"
                        onchange={presses.set_meter.clone()} />
                }
            });

            html! {
                <row>
                    {meter}
                    <TapSelect
                        current={source}
                        prompt={self.l10n.text("strip-source-tap-title")}
                        help={self.l10n.text("strip-source-tap-hint")}
                        purpose="source-tap"
                        onchange={presses.set_source.clone()} />
                </row>
            }
        });

        // What a strip's signal runs through, in order. Always on show: an effect
        // nobody can see is one nobody remembers is on.
        let chain = if let Some(host) = target.host().filter(|_| !look.midi) {
            // The one being carried, if it came out of *this* rail. A copy is
            // not taken out of anything, so nothing is dimmed for one.
            let carried = self.carry.get();
            let lifted = carried.filter(|c| c.from == host).map(|c| c.plugin_id);

            let slot = |plugin: &ChainSlot| {
                let id = plugin.id;
                let enabled = plugin.enabled;

                // The power button is the whole of what a click on it means, so it
                // does not also select the effect. It carries the effect and not the
                // state, like every other toggle here.
                let onpower = link.callback(move |e: MouseEvent| {
                    e.stop_propagation();
                    Msg::TogglePluginEnabled(id)
                });

                let onopen = link.callback(move |_: MouseEvent| Msg::TogglePlugins(Some(id)));

                let title = self.l10n.msg(
                    if enabled {
                        "strip-chain-slot-engaged"
                    } else {
                        "strip-chain-slot-bypassed"
                    },
                    &args([("effect", plugin.kind.label())]),
                );

                // Which side of the fader an effect sits on is marked the same
                // way the editor marks it, because it is the same fact: a slot
                // that is red here is the slot that is red there.
                let side = if plugin.post_fader {
                    "post-fader"
                } else {
                    "pre-fader"
                };

                let ondragstart = link.callback(move |event: DragEvent| {
                    // A drag that carries nothing never starts in Firefox. `copyMove`
                    // rather than `move`, since holding shift over a gap turns this
                    // into a copy.
                    if let Some(transfer) = event.data_transfer() {
                        transfer.set_effect_allowed("copyMove");
                        _ = transfer.set_data("text/plain", "effect");
                    }

                    Msg::ChainDragStart(id)
                });

                let ondragend = presses.chain_drag_end.clone();

                // The address goes on the power button rather than on the slot:
                // what is learnable here is the switch, and a right-click on the
                // slot itself opens the effect the way a press does.
                let power = ControlAddress::Plugin {
                    host,
                    plugin: id,
                    control: api::PluginControl::Enabled,
                };

                html! {
                    <chain-slot
                        key={format!("{id}")}
                        class={classes!(
                            side,
                            (!enabled).then_some("bypassed"),
                            (lifted == Some(id)).then_some("dragging"),
                        )}
                        {title}
                        draggable="true"
                        onclick={onopen}
                        {ondragstart}
                        {ondragend}
                    >
                        <button
                            type="button"
                            class="chain-power icon power"
                            data-control={power.to_string()}
                            onclick={onpower}
                        />
                        <span class="chain-name">{plugin.kind.tag()}</span>
                    </chain-slot>
                }
            };

            // One addressable gap in the rail, closed to a hairline until something
            // is carried. It is also where an effect is added, there being no room
            // on a strip for a separate control. Revealed by a mode, never a hover:
            // the gaps opening move every slot below them. See `Look::editing`.
            let adding = look.editing;

            let zone = |insertion: Insertion, position: u32| {
                let ondragover = link.callback(move |event: DragEvent| {
                    // Without this the browser refuses the drop outright; and
                    // without stopping it the strip beneath would take the
                    // hover as an offer to reorder the whole strip.
                    event.prevent_default();
                    event.stop_propagation();

                    let over = Over::of(&event, insertion, position);

                    if let Some(data) = event.data_transfer() {
                        data.set_drop_effect(over.drop_effect());
                    }

                    Msg::ChainHoverDrop(over)
                });

                let ondragleave =
                    link.callback(move |_: DragEvent| Msg::ChainLeaveDrop(insertion, position));

                let ondrop = link.callback(move |event: DragEvent| {
                    event.prevent_default();
                    event.stop_propagation();
                    Msg::ChainDrop(Over::of(&event, insertion, position))
                });

                let picking = self.chain_add == Some((insertion.to_chain(), position));

                // Only while the surface is unlocked. Offered otherwise, it
                // would be a press that opens a menu in the middle of a mix.
                let onclick = adding.then(|| {
                    link.callback(move |event: MouseEvent| {
                        // The strip beneath would otherwise read the press as
                        // one on itself, the way it reads a hover as an offer
                        // to reorder.
                        event.stop_propagation();
                        Msg::OpenAdd(Some((insertion, position)))
                    })
                });

                let aimed = self
                    .chain_over
                    .filter(|over| over.is_at(insertion, position));

                html! {
                    <chain-drop
                        class={classes!(
                            if insertion.is_post_fader() { "post-fader" } else { "pre-fader" },
                            aimed.map(|_| "target"),
                            aimed
                                .filter(|over| over.transfer == Transfer::Copy)
                                .map(|_| "copying"),
                            picking.then_some("picking"),
                        )}
                        ref={if picking { self.add_anchor.clone() } else { Default::default() }}
                        title={adding.then(|| self.l10n.text("fx-add-here"))}
                        {ondragover}
                        {ondragleave}
                        {ondrop}
                        onclick={onclick.unwrap_or_default()}
                    >
                        if adding {
                            <span class="icon plus chain-add" aria-hidden="true" />
                        }
                    </chain-drop>
                }
            };

            // The fader is drawn where it sits in the signal, so a chain reads top to
            // bottom. A route has no chain, and the rail is then just the marker,
            // which still leaves every fader at the same height.
            let fader = html! {
                <chain-slot class="chain-fader" title={self.l10n.text("strip-chain-fader-hint")}>
                    <span class="icon adjustments-vertical" />
                    <span class="chain-name">{self.l10n.text("strip-chain-fader")}</span>
                </chain-slot>
            };

            // Each side of the fader is its own run with a gap either end of every
            // slot: the gaps below the last pre-fader slot and above the first
            // post-fader one are two different moves.
            let mut rail = Vec::new();

            for (insertion, post_fader) in
                [(Insertion::PreFader, false), (Insertion::PostFader, true)]
            {
                if post_fader {
                    rail.push(fader.clone());
                }

                let mut position = 0;

                for plugin in look.chain.iter().filter(|p| p.post_fader == post_fader) {
                    rail.push(zone(insertion, position));
                    rail.push(slot(plugin));
                    position += 1;
                }

                rail.push(zone(insertion, position));
            }

            // Anchored to the gap that was pressed, which is why the strip holds
            // the anchor rather than the surface: the surface would need a
            // handle on every gap of every rail on it to know where to put this.
            let picker = self.chain_add.map(|(insertion, _)| {
                html! {
                    <PluginPicker
                        anchor={self.add_anchor.clone()}
                        l10n={self.l10n.clone()}
                        {insertion}
                        on_close={presses.close_add.clone()}
                        on_pick={presses.add.clone()}
                    />
                }
            });

            html! {
                <>
                    // Every rail opens while *anything* is being carried, not
                    // just the one it came out of: that is what makes the other
                    // strips somewhere to drop it.
                    <chain class={classes!(
                        self.carry.is_carrying().then_some("dragging"),
                        adding.then_some("adding"),
                    )}>
                        { for rail }
                    </chain>
                    {picker}
                </>
            }
        } else {
            // A strip with nowhere to put an effect still has the rail, empty, so a
            // DCA beside a port has its fader at the same height. No gaps, there
            // being nothing to drop into.
            html! { <chain class="empty" /> }
        };

        // The second of these is the strip's own state and not the eye's.
        // `_mix.scss` used to read it off the eye with `:has(block.shown.hidden)`,
        // which stopped matching the day the eye moved into the menu: a
        // `ContextMenu` draws through the portal, so the eye is not inside the
        // strip in the DOM at all and a hidden strip quietly stopped being faded.
        let classes = classes!(
            match look.reorder {
                Some(Reorder::Source) => Some("dragging"),
                Some(Reorder::Target) => Some("drop-target"),
                Some(Reorder::Idle) | None => None,
            },
            look.shown.is_some_and(|shown| !shown).then_some("hidden"),
        );

        // One name per strip, of the thing being worked. A send is the one
        // ambiguous case, being a fader belonging to neither strip it names, so it
        // is marked and its hint spells the route out. The name doubles as the drag
        // handle, being the one part of a strip that is not a control.
        let name_band = {
            let name = look.name.clone();

            let mut title = match &look.feeds {
                Some(feeds) => self.l10n.msg(
                    "strip-name-feeding",
                    &args([("name", feeds.from.as_str()), ("bus", feeds.into.as_str())]),
                ),
                None => name.clone(),
            };

            // Only where there is somewhere to move to. Not the lock's: a drag is
            // taken by the name band and never by a control.
            let movable = look.reorder.is_some();

            if movable {
                title.push_str(&self.l10n.text("strip-name-drag"));
            }

            // The transfer carries a word rather than the strip's name: a drag that
            // carries nothing never starts in Firefox, and what is dragged is
            // resolved from what the surface knows (`MixView::drag`). See
            // [`Presses`].
            let ondragstart = presses.drag_start.clone();
            let ondragend = presses.drag_end.clone();

            html! {
                // The whole strip rather than a channel of it: this names what the
                // fader below moves. A DCA answers `SampleSource::None`, the one
                // band with no meter; see `components::Channel`.
                <Channel
                    {title}
                    draggable={movable}
                    {ondragstart}
                    {ondragend}
                    style={look.style}
                    source={target.sample()}
                >
                    if look.feeds.is_some() {
                        <span class="icon arrow-down-circle" style={look.style.icon_style()} />
                    }

                    // One glyph, the absence of fader, trim and rail having already
                    // said it: this is so an idle channel still says what it is.
                    // Drawn in the channel's own colour.
                    if look.midi {
                        <span class="icon musical-note" style={look.style.icon_style()} />
                    }

                    // A strip is sixty-four pixels wide and only six characters fit at
                    // the strip's own size, so a longer name is set smaller down to a
                    // floor and only what is past that is clipped. The length crosses
                    // as a custom property; see `components::name_length`.
                    <span style={name_length(&name)}>{name.clone()}</span>
                </Channel>
            }
        };

        // A strip is a drop target over its whole area, the name being a small thing
        // to aim at. A strip that cannot be reordered takes no listeners, so the
        // browser refuses the drop rather than swallowing it; nor does any strip
        // while an effect is in the air, which would otherwise read as an offer to
        // move whatever it passed over.
        let (ondragover, ondrop) = match look.reorder.filter(|_| !self.carry.is_carrying()) {
            Some(_) => (Some(presses.drag_over.clone()), Some(presses.drop.clone())),
            None => (None, None),
        };

        // Pressing the readout and double-clicking the fader are the same gesture:
        // back to unity. It is [`Slider`]'s `detent`, where a shift-press lands
        // too.
        let unary_gain = presses.unary.clone();
        // The number alone: the unit is on the fader's own scale an inch below,
        // and there are two readings on this line now. See `>readouts` in
        // `style/_mix.scss`, and the hints that say which is which.
        let gain_display =
            gain::to_db(gain::to_gain(self.gain.get(), gain::FADER_STEPS)).to_string();

        // Trim exists only at the head of an input port's strip, and balance only
        // where there are two channels to sit between. A knob that does not apply is
        // not drawn; alignment is the rail's job, see `StripTarget::signal`.
        let trim = look.trim.map(|value| {
            html! {
                <Rotary
                    name={self.l10n.text("strip-trim")}
                    label={self.l10n.text("strip-trim-label")}
                    readout={Readout::TrimDb}
                    address={Some(ControlAddress::Strip { strip: target.strip(), control: StripControl::Trim })}
                    value={gain::trim_from_gain(value)}
                    min={gain::TRIM_MIN}
                    max={gain::TRIM_MAX}
                    // A tenth of a dB per notch is too fine to aim with, so the
                    // wheel steps whole dB, and two tenths on the fine pass.
                    step={10}
                    disabled={ctx.props().disabled}
                    onchange={presses.trim.clone()} />
            }
        });

        let balance = look.balance.map(|value| {
            html! {
                <Rotary
                    name={self.l10n.text("strip-balance")}
                    label={self.l10n.text("strip-balance-label")}
                    readout={Readout::Balance}
                    address={Some(ControlAddress::Strip { strip: target.strip(), control: StripControl::Balance })}
                    value={gain::balance_from_value(value)}
                    min={gain::BALANCE_MIN}
                    max={gain::BALANCE_MAX}
                    disabled={ctx.props().disabled}
                    onchange={presses.balance.clone()} />
            }
        });

        // The knobs take a row of their own, the same row everything else here
        // takes: two of them, one, or none at all.
        let knobs = (trim.is_some() || balance.is_some()).then(|| {
            html! {
                <row>
                    {trim}
                    {balance}
                </row>
            }
        });

        // One button per channel, above the trim: polarity and trim are both
        // corrections applied as the signal arrives. Per channel rather than per
        // port, which is the case the switch exists for — two mics on one source,
        // one from a preamp that disagrees. The glyph is the state rather than a
        // lamp beside it, so a surface reads as a shape per channel.
        let polarity = look.polarity.into_iter().flat_map(|polarity| {
            let channels = look.channels;
            let l10n = self.l10n.clone();
            let link = link.clone();

            (0..channels).map(move |channel| {
                let inverted = polarity.inverted(channel);

                // Shared with the surface, which names the same channel in the
                // menu that borrows this button; see `control::channel_name`.
                let name = channel_name(channels, channel, &l10n);

                let title = l10n.msg(
                    if inverted {
                        "strip-polarity-restore"
                    } else {
                        "strip-polarity-invert"
                    },
                    &args([("channel", &*name)]),
                );

                Block::new("polarity", "polarity", title)
                    .icon(if inverted {
                        "minus-circle"
                    } else {
                        "ellipsis-horizontal-circle"
                    })
                    .pressed(inverted)
                    .address(
                        ControlAddress::Strip {
                            strip: target.strip(),
                            control: StripControl::Polarity { channel },
                        },
                        &self.global,
                    )
                    .onclick(
                        link.callback(move |_: MouseEvent| Msg::SetPolarity(channel, !inverted)),
                    )
            })
        });

        let confirm = self.confirm_remove.then(|| {
            html! {
                <Confirm
                    prompt={self.l10n.text("strip-remove-prompt")}
                    cost={self.l10n.msg(
                        "strip-remove-cascade",
                        &args([("name", look.name.as_str())]),
                    )}
                    action={self.l10n.text("strip-remove")}
                    anchor={self.remove_anchor.clone()}
                    onconfirm={presses.confirm_remove.clone()}
                    oncancel={presses.dismiss_remove.clone()}
                    test="strip-remove-confirm"
                />
            }
        });

        // **Everything about this strip that is not reached for mid-mix.**
        //
        // A strip is a column the width of a fader, read across a run of twenty
        // of them, and every button standing in it is one more thing to look
        // past to find the mute. So what stays on the strip is what a hand
        // actually goes to while a mix is running — the fader, mute, solo, arm,
        // the analyzer, the effects rail, and the surface's own eye and bin —
        // and everything that is *set once and left* moves in here.
        //
        // The controls themselves are the same controls: the same blocks, the
        // same knobs carrying the same addresses, the same tap points. Only the
        // room they are given differs, which is why they carry their names here
        // and only their glyphs on the strip.
        let strip_menu = self.menu_open.then(|| {
            html! {
                <ContextMenu
                    icon="ellipsis-horizontal"
                    // Headed by the strip's own name: a menu opened from one of
                    // twenty identical columns has to say which one it is about,
                    // and the name is what the strip is called everywhere else.
                    prompt={look.name.clone()}
                    anchor={self.menu_anchor.clone()}
                    on_close={presses.close_menu.clone()}
                >
                    // **Everything that opens something about this strip**, in
                    // the order the signal is asked about: what it is, how it is
                    // wired, and then the two ends of that wiring.
                    //
                    // Unheaded, and deliberately: it stands directly under the
                    // menu's own heading, which is the strip's name, and a run
                    // of rows that each say what they open needs nothing above
                    // them saying that they open something. A heading earns its line
                    // by telling two sections apart; the first one has nothing
                    // above it to be told apart from.
                    <menu-group>
                        {config}
                        {for routes_in}
                        {for routes_out}
                        {for watch}
                        {for rules}
                        {for receives}
                        {for sends}
                        {raw}
                    </menu-group>

                    // **Two sections, because they are two kinds of control.**
                    //
                    // Both sat under one heading — *Head of the strip* — which
                    // named where they are in the signal rather than what either
                    // of them does, and so said nothing to a reader who was not
                    // already thinking in signal order. It was also only half
                    // true: a bus has a balance and no head at all.
                    //
                    // What actually divides them is the answer each gives. A
                    // polarity is a switch, one per channel, and it is either
                    // flipped or it is not; a trim and a balance are continuous,
                    // and each of them is a level. So each says what it is.
                    if look.polarity.is_some() {
                        <menu-label>{self.l10n.text("strip-polarity-title")}</menu-label>
                        {row(polarity)}
                    }

                    // Whichever of the two this strip has: an input port is
                    // trimmed, a stereo one is balanced, a stereo bus is balanced
                    // and not trimmed. The heading holds for any of the three,
                    // which is why it is not *Trim and balance* — and why it does
                    // not restate the labels on the knobs themselves.
                    if knobs.is_some() {
                        <menu-label>{self.l10n.text("strip-levels-title")}</menu-label>
                        {knobs}
                    }

                    // **Two taps, two questions, two headings.**
                    //
                    // They are the same four points drawn with the same widget,
                    // which is why they stood under one — and what they decide
                    // could hardly be further apart. One is where this strip's
                    // own level is *read*; the other is which point of the source
                    // strip actually *travels* down this route, which is to say
                    // whether the bus at the far end hears anything at all.
                    //
                    // Under one heading they were two identical buttons with
                    // nothing between them saying which was which, and the one
                    // that matters is the second.
                    if meter.is_some() {
                        <menu-label>{self.l10n.text("strip-meter-tap-title")}</menu-label>
                        {meter}
                    }

                    if source.is_some() {
                        <menu-label>{self.l10n.text("strip-source-tap-heading")}</menu-label>
                        {source}
                    }

                    // **Whether the strip is here at all**, asked at both scales
                    // and answered by one run of two: the eye takes it off *this*
                    // mixer, and the bin takes it off every mixer at once.
                    //
                    // They were two sections — a headed one for the eye and an
                    // unheaded row for the bin — which put the widest gap in the
                    // menu between the two questions most alike, and drew each as
                    // a button the width of the panel. One run says what they
                    // have in common and what separates them at the same time:
                    // they are read together, and the second is the one wearing
                    // the danger colour.
                    //
                    // **Still last, and still nothing but a prompt guards it.**
                    // The bin is the one press here that cannot be pressed again
                    // to undo it; what makes that safe is [`Confirm`] and where
                    // the menu is, not the distance to the button above it.
                    //
                    // The heading went with the merge rather than being reworded:
                    // *On this mixer* was true of the eye and false of the bin,
                    // and it was already the first sentence of the eye's own
                    // hint.
                    if visibility.is_some() || remove.is_some() {
                        <separator />

                        <menu-group>
                            {for visibility.into_iter().chain(remove)}
                        </menu-group>
                    }
                </ContextMenu>
            }
        });

        // What opens it. Where the cog and the routes button stood, which is
        // where a hand already looks for "what else is there about this strip".
        let menu = Block::new("menu", "strip-menu", self.l10n.text("strip-menu"))
            .icon("ellipsis-horizontal")
            .active(self.menu_open)
            .anchor(self.menu_anchor.clone())
            .onclick(presses.menu.clone());

        html! {
            <>
            <strip
                data-test="strip"
                data-target-type={target.kind()}
                // What it carries, so a test can name a MIDI strip and a
                // stylesheet could reach one. Only where it *is* one: an
                // attribute saying `audio` on every strip on an audio desk is
                // noise on every one of them.
                data-signal={look.midi.then_some("midi")}
                class={classes}
                {ondragover}
                {ondrop}
            >
                {name_band}
                {row(link_row)}
                {row([menu])}

                // A route's two taps, at the head of the strip because that is
                // where the route reads and because it is the half of a strip
                // that is always on screen: everything below the fader is cut
                // off by a panel shorter than the fader is tall, which a routes
                // mixer sharing a dock very often is — and a control put there
                // to be found is one that has to be in view to be found.
                {rail_taps}

                {row(plugins)}
                {chain}
                {row(switches.into_iter().flatten())}
                {row(midi_switches.into_iter().flatten())}
                {row(record)}

                // The reading and the fader itself go together, and go together
                // with the switches above: a route has no level of its own, so
                // there is nothing to read out and nothing to move. The meter
                // below stays, because a route is read *by* what it carries.
                //
                // **The two questions a strip is read for, a row each**: where
                // the fader has been pushed, and how loud that came out. They
                // stand on the ground a control does at control height, so they
                // read as part of the run of buttons above them rather than as a
                // caption that happens to have been put there — which is what a
                // bare bold number between two rows of blocks was.
                if look.fader.is_some() && !look.midi {
                    <readouts>
                        <readout
                            class="clickable"
                            data-test="position"
                            title={self.l10n.text("strip-gain-unity")}
                            onclick={unary_gain}
                        >
                            {gain_display}
                        </readout>

                        // The marker's own value. Its own component because the marker
                        // is ballistics and only exists between frames, which is also
                        // why the strip does not re-render to carry it; see
                        // [`PeakReadout`]. Dimmed where the meter below is.
                        <PeakReadout
                            sample_source={target.sample()}
                            class={classes!((!signal).then_some("unavailable"))}
                            title={self.l10n.text("strip-peak")} />
                    </readouts>
                }

                <controls>
                    // Every meter together on one side of the fader, in channel
                    // order: two channels are read against each other, and a fader
                    // between them cannot be compared at a glance. They stay
                    // whatever is passing through, dimmed, since a fader is read
                    // against its meter. The run decides which bars there are rather
                    // than a bar recolouring itself, so a channel carrying both has
                    // somewhere to put the second. A yellow bar only where there is
                    // no audio, or it would report a level that does not exist.
                    <meters class={classes!((look.channels < 2).then_some("mono"))}>
                        if look.audio {
                            { for (0..look.channels.max(1)).map(|channel| html! {
                                <Meter
                                    sample_source={target.sample()}
                                    channel={channel}
                                    midi=false
                                    class={classes!((!signal).then_some("unavailable"))} />
                            }) }
                        }

                        if look.midi {
                            <Meter
                                sample_source={target.sample()}
                                channel={0usize}
                                midi=true
                                class={classes!((!signal).then_some("unavailable"))} />
                        }
                    </meters>

                    // The one fader, drawn to whatever room the group has; see
                    // [`Slider`]. A strip says only which travel it is on, so this
                    // and the same fader on a control surface are one control.
                    if look.fader.is_some() && !look.midi {
                        <Slider
                            value={self.gain.get() as i32}
                            min={0}
                            max={MAX as i32}
                            detent={gain::UNARY as i32}
                            scale={Scale::Fader}
                            notch={NOTCH}
                            disabled={ctx.props().disabled}
                            address={Some(ControlAddress::Strip { strip: target.strip(), control: StripControl::Gain })}
                            onchange={presses.set_gain.clone()} />
                    }
                </controls>

                // The bottom row: what is analyzed. Where a non-route strip reads
                // from is on the menu, being a point set once and left. Nothing to
                // transform on a sequence, so nothing to analyse.
                if !look.midi {
                    {row([analyze])}
                }
            </strip>

            // The prompt is armed from a row inside the menu, so both are up at once.
            // Both are drawn through the portal at the root of the document, which
            // keeps the question reachable over the menu that asked it; see
            // `mixer::removing_a_strip_is_asked_about_from_its_menu`.
            {confirm}
            {strip_menu}
            </>
        }
    }
}

/// **One row of a strip's menu.**
///
/// A `Block` is the rail's widget: it brings the rail's ground, its own fill
/// and a glyph sized for a column one control wide, so a run of them inside a
/// menu reads as a strip of toolbar pasted into it. A menu row is a row - an
/// icon, a name, and the width of the menu to press on - and `.menu-item` is
/// what every other menu in the application is already built out of.
///
/// What is drawn this way is the presses: the six that open something, the eye,
/// and the bin. The controls below them stay blocks, because they are the same
/// controls the rail carries with more room and their names - a polarity is a
/// switch and a trim is a knob, and neither is a row of a list.
struct MenuRow {
    test: &'static str,
    icon: &'static str,
    title: AttrValue,
    label: AttrValue,
    onclick: Callback<MouseEvent>,
    disabled: bool,
    active: bool,
    danger: bool,
    extra: Option<&'static str>,
    anchor: Option<NodeRef>,
}

impl MenuRow {
    fn new(
        test: &'static str,
        icon: &'static str,
        title: impl Into<AttrValue>,
        label: impl Into<AttrValue>,
        onclick: Callback<MouseEvent>,
    ) -> Self {
        Self {
            test,
            icon,
            title: title.into(),
            label: label.into(),
            onclick,
            disabled: false,
            active: false,
            danger: false,
            extra: None,
            anchor: None,
        }
    }

    /// A side with no answer is drawn and dimmed rather than left out, so the
    /// menu is the same shape on a strip that has one; see [`Look::receives`].
    fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Lit: the state this row stands for is the one in force.
    fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    /// The one press in a menu that cannot be pressed again to undo it. It is
    /// said in the colour rather than as a fill, this still being a row of a
    /// list; see `.menu-item.danger`.
    fn danger(mut self) -> Self {
        self.danger = true;
        self
    }

    fn extra(mut self, extra: Option<&'static str>) -> Self {
        self.extra = extra;
        self
    }

    /// Where a prompt opened by this row stands.
    fn anchor(mut self, anchor: NodeRef) -> Self {
        self.anchor = Some(anchor);
        self
    }

    fn render(self) -> Html {
        let Self {
            test,
            icon,
            title,
            label,
            onclick,
            disabled,
            active,
            danger,
            extra,
            anchor,
        } = self;

        html! {
            <button
                ref={anchor.unwrap_or_default()}
                type="button"
                class={classes!(
                    "menu-item",
                    extra,
                    active.then_some("active"),
                    danger.then_some("danger"),
                )}
                data-test={test}
                disabled={disabled}
                {title}
                onclick={(!disabled).then_some(onclick)}
            >
                <span class={classes!("icon", icon)} aria-hidden="true" />
                <span>{label}</span>
            </button>
        }
    }
}
