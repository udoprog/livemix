//! One strip of the mixing surface, and the whole of what one is.
//!
//! A strip is told *which fader it is* and nothing else. Everything it draws it
//! reads from the model against that target, and everything it changes it writes
//! there itself, which is what makes the same component a port, a bus, a send
//! and a DCA alike. It was handed all of that down instead, as thirty-odd
//! properties and twenty callbacks, and the trouble with that arrangement was
//! never its size: it was that the surface above had to know, for every strip on
//! it, which controls that strip had and what each of them meant. Two places
//! knew what a bus was.
//!
//! What is left on `Props` is the two things a strip genuinely cannot work out
//! (which mixer it is drawn in, and whether the connection is up), because
//! neither is a fact about the fader.
//!
//! The strip *watches* the model rather than being redrawn by whoever owns it.
//! Yew skips `changed` entirely when properties compare equal, so a component
//! reading state it was not handed has to subscribe to it; and subscribing is
//! also what makes a fader drag cost one strip's render instead of every
//! strip's. What arrives is only ever "something moved here", so the strip
//! rebuilds its [`Look`] and redraws only if what it would draw has actually
//! changed. That check is the whole of the redraw discipline, and it earns its
//! keep by being an exhaustive read of the model rather than a hand-written list
//! of the fields worth watching.

use api::{
    BusId, ChainHost, ChannelMap, ControlStrip, ControlTarget, DcaId, DcaTarget, Direction,
    Insertion, PluginId, PluginKind, Polarity, PortId, Style, Transfer,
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
    Carry, ContextMenu, GraphFilter, OpenWindows, Over, RoutingFilter, RulesFilter, WindowKind,
};
use crate::wheel::Notch;

const MAX: u32 = gain::FADER_MAX;

/// One notch of the wheel on a fader: a two-hundredth of its travel, which is
/// about a fifth of a decibel over the region a fader is ridden in. This is the
/// notch every other control here is scaled against.
const NOTCH: Notch = Notch::new(5);

/// Which fader a strip is, which is the whole of what a strip is told.
///
/// A send is its own variant because it is its own fader: the send's, ahead of
/// the bus, not the port's. It is *not* its own [`StripKey`]: what the view
/// hides and what a drag carries is the input port feeding it, because the
/// sends section stands in for the inputs section and a strip there is the same
/// strip that was there a moment ago. That is why a send offers the eye and the
/// bin at all, and why both act on the port.
///
/// A DCA's assignments take the same section over, and a strip drawn there is
/// simply [`StripTarget::Port`]: the fader under it is that port's own, so it is
/// that port's strip, with the one button that says whether the DCA rides it.
// Ordered and hashed because a `ControlAddress` names one of these and is a key
// in its own right: it is compared, sorted and looked up wherever a cell holds
// one. Free to derive, since every field is an identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum StripTarget {
    /// An input or output port.
    Port(Direction, PortId),
    /// One source feeding a bus, as its own fader sees it.
    Send(BusId, PortId),
    /// A bus: the master strip its sources are summed into.
    Bus(BusId),
    /// A fader carrying no signal, only the strips assigned to it.
    Dca(DcaId),
    /// One destination a bus's mix is delivered to.
    ///
    /// **The first of the two strips here with no level of its *own***, which is
    /// a fact about the model rather than something left out: the mix has
    /// already passed the bus fader and both of its chains by the time it
    /// reaches a destination, so a destination is nothing but a channel
    /// assignment. What the strip rides is therefore the far end's fader; see
    /// [`StripTarget::control`].
    BusOut(BusId, PortId, Flow),
    /// One direct out: an input port delivered straight to an output port, with
    /// no bus in between.
    ///
    /// The same from the other end: what rides a direct out is the source
    /// strip's own fader, which is the one on the surface. Named by both ports
    /// because that is what the link is; the source comes first, which is the
    /// way the signal travels.
    Direct(PortId, PortId, Flow),
}

/// Which way along a route a strip is looking.
///
/// **A route joins two strips, so it is drawn twice** — once among what one
/// strip sends and once among what the other receives — and the two readings
/// differ in exactly one thing: which end is the *far* one. The far end is what
/// names the strip and what its meter reads, because the near end is the strip
/// the whole section is about and is already on screen.
///
/// Carried in the target rather than worked out from it, because it cannot be
/// worked out from it: `Direct(a, b)` is one link, and whether it is `a`'s send
/// or `b`'s receive is a fact about the run it is drawn in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Flow {
    /// Drawn among what a strip sends, so the far end is where it goes.
    Sends,
    /// Drawn among what feeds a strip, so the far end is where it comes from.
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
    ///
    /// What that decides is the handful of things a route has no answer to: it
    /// carries no level of its own, it is not hidden from a view, and it is not
    /// dragged into a different place — it is *where it is*, which is beside the
    /// strip whose sends or receives are on show.
    #[inline]
    pub(crate) fn is_route(self) -> bool {
        matches!(self, StripTarget::BusOut(..) | StripTarget::Direct(..))
    }

    /// The fader this strip rides, as [`api::UpdateStateRequest`] names it, or
    /// `None` where it rides none.
    ///
    /// **A route rides the far end's**, which is the only level there is: a bus
    /// destination and a direct out are *links*, and the model carries no gain on
    /// one — what moves the bus mix arriving at an output is that bus's master,
    /// and what moves a direct out is the source strip's own fader. So the fader
    /// on a route strip is that strip's, exactly as a strip in a DCA's
    /// assignments is the port's own strip whole: riding it does not move it
    /// anywhere else, which is what makes it safe to show the real one. Drawn
    /// fader-less instead, a receives run was a column of levels that could be
    /// read and not touched, while the *sends* run beside it had a fader on every
    /// strip — one question answered two ways.
    ///
    /// It is [`StripTarget::key`]'s answer said as a control, and it has to stay
    /// that: a fader has one address (`ControlAddress::Strip`, which spells the
    /// key), so a route drawing a different one would be a second name for a
    /// control a surface already holds.
    #[inline]
    pub(crate) fn control(self) -> Option<ControlTarget> {
        Some(self.strip().target())
    }

    /// The same answer as an *address*: which strip a control drawn on this one
    /// belongs to.
    ///
    /// **A route resolves to the strip at the far end of it**, which is what
    /// [`Self::control`] above already says about the fader: a direct out rides
    /// the source strip's own fader, so a control drawn on it is that strip's
    /// control and not a second one. Doing that here rather than only when the
    /// address is written down is the point — an address that normalized itself
    /// on the way to storage but not in memory is two addresses that compare
    /// unequal and store identically, so a surface would hold both and think it
    /// held one.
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
    ///
    /// A route has nothing of its own to edit — no name, no colours, no layout —
    /// so what its cog opens is the strip at the far end of it, which is the one
    /// it is named after and the one somebody looking at it is asking about.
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
    ///
    /// A send does not: it is a signal on its way through, not a place
    /// processing can be inserted. Nor does a DCA, which carries no signal at
    /// all.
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
    ///
    /// The same two members [`Self::host`] answers for, and not by coincidence:
    /// both are asking which strips have a signal of their own. A send does not
    /// — its four points are the source port's — and a DCA carries none at all.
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

    /// The window saying where this strip is *wired*, or `None` for one with no
    /// wiring of its own to show.
    ///
    /// A port's is its own side of the patchbay narrowed to it; a bus is not
    /// wired to the graph at all, so what answers for it is the routing matrix
    /// filtered to it. A send is a port's route into a bus, so its wiring is
    /// that port's: the same window its strip in the inputs column opens, since
    /// it is the same port.
    #[inline]
    fn routes(self) -> Option<WindowKind> {
        match self {
            StripTarget::Port(direction, id) => {
                Some(WindowKind::Graph(GraphFilter::port(direction, id)))
            }
            StripTarget::Send(_, port) => {
                Some(WindowKind::Graph(GraphFilter::port(Direction::Input, port)))
            }
            StripTarget::Bus(id) => Some(WindowKind::Routing(RoutingFilter::bus(id))),
            StripTarget::Dca(_) => None,
            // A route's wiring is the far end's, which is where everything else
            // about it already points.
            StripTarget::BusOut(bus, port, flow) => Some(match flow {
                Flow::Sends => WindowKind::Graph(GraphFilter::port(Direction::Output, port)),
                Flow::Receives => WindowKind::Routing(RoutingFilter::bus(bus)),
            }),
            StripTarget::Direct(from, to, flow) => Some(match flow {
                Flow::Sends => WindowKind::Graph(GraphFilter::port(Direction::Output, to)),
                Flow::Receives => WindowKind::Graph(GraphFilter::port(Direction::Input, from)),
            }),
        }
    }

    /// The rules behind this strip's links, for the strips that have any.
    ///
    /// **Beside [`Self::routes`] rather than inside it.** The patchbay is what a
    /// port is wired to *now* and the rules are what it asks to be wired to,
    /// which is the difference between a reading and a setting: a device that is
    /// unplugged has no links and still has its rules, and that is exactly when
    /// somebody wants them. Reaching them meant opening the patchbay and finding
    /// the button in it.
    ///
    /// Only a port has any. A bus is not wired to the graph at all, and a route
    /// is a link *inside* livemix — what either of them shows is the far end's,
    /// which is where every other button on those strips already points.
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
    ///
    /// **The strip's own row, not the far end's**, which is where this parts
    /// company with every other window button here. A route *is* a row — a send
    /// carries a strip's worth of settings, a destination carries the map it
    /// folds through — so there is something of its own to show, and the far
    /// end's row is one press away on the far end's own strip. Everything else
    /// on a route points outward because a route has no name, no colours and no
    /// level; it does have a row.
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
    ///
    /// A DCA is the one that none does: it moves other faders and carries
    /// nothing itself, so it has no level to meter and nothing to analyze. A
    /// control that cannot act is *removed* rather than drawn inert: a button
    /// that does nothing still asks to be read, and a row of strips is quicker
    /// to read across when what is on one is what it can do. Alignment is kept
    /// by the chain rail instead, which expands to take up whatever the missing
    /// controls would have, so every fader on the surface still starts and ends
    /// at the same height.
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

pub(crate) enum Msg {
    /// A part of the model this strip can draw from moved.
    ///
    /// Named rather than collapsed into one message, so that the change can be
    /// checked against this strip before anything is read: a bus's notice fires
    /// for every send feeding it, and a port's for every port on the surface.
    PortsChanged(Change<PortId>),
    BusesChanged(Change<BusId>),
    DcasChanged(Change<DcaId>),
    PluginsChanged(Change<ChainHost>),
    /// What livemix is waiting to learn moved, which may be a control on this
    /// strip.
    MidiLearnChanged,
    SetL10n(L10n),
    SetMixView(MixView),
    SetOpenWindows(OpenWindows),
    /// The shared carry changed: an effect was picked up or put down, anywhere.
    SetCarry(Carry),
    /// A position the fader beside this strip has been moved to. Where it *is*
    /// between one of these and the next is [`Slider`]'s answer, not this
    /// component's: a wheel notch, an arrow key and a drag are all movements
    /// from where the hand left the control, and only the control knows that.
    SetInput(u32),
    SetTrim(i32),
    SetBalance(i32),
    /// Invert or restore one channel of an input port.
    SetPolarity(usize, bool),
    /// Mute, solo, analyze: the switch is flipped from whatever the model says
    /// it is now, so the press that flips it carries nothing.
    ToggleMute,
    ToggleSolo,
    ToggleAnalyze,
    /// Arm this strip for recording, or disarm it.
    ///
    /// Carries no value, like every other toggle here: a press holding `!record`
    /// would have to be rebuilt every time the arm moved, which is the render
    /// this component is careful to keep cheap.
    ToggleRecord,
    /// Move where this strip's meter and analyzer read.
    SetMeter(Insertion),
    /// Open the edit window on this strip, and the window saying where it is
    /// wired.
    OpenConfig,
    OpenRoutes,
    /// And the rules behind those links, which is the same question asked of
    /// what the port *asks* for rather than of what it currently has.
    OpenRules,
    /// And what is actually stored against this strip, key by key.
    OpenRaw,
    /// Show what feeds this strip, or what it feeds, in a mixer of its own.
    ///
    /// One message with a direction rather than two, because the two presses
    /// do exactly the same thing and differ only in which way they look; see
    /// [`Flow`].
    ShowRoutes(Flow),
    /// Show or hide this strip in the mixer it is drawn in.
    ToggleShown,
    /// Route this send, or take the route out; assign this strip to the DCA
    /// whose targets are on show, or take it out from under it.
    ToggleLinked,
    /// Open this strip's effects, or close them if they are already up, working
    /// on one of them if the press named one.
    TogglePlugins(Option<PluginId>),
    /// Engage or bypass one effect from the rail it sits in.
    TogglePluginEnabled(PluginId),
    /// An effect in the rail was picked up, hovered over a gap, or let go of.
    /// The carry itself is shared (see [`Carry`]); what a gap is *over* is not,
    /// because only the rail under the pointer redraws for it.
    ChainDragStart(PluginId),
    ChainDragEnd,
    ChainHoverDrop(Over),
    ChainLeaveDrop(Insertion, u32),
    ChainDrop(Over),
    /// Ask which effect goes in one of the rail's gaps, or drop the question.
    /// The gap is the answer to *where*, asked and answered by the same press,
    /// which is what a `+` sitting in the gap means.
    OpenAdd(Option<(Insertion, u32)>),
    /// Put the picked effect wherever [`Msg::OpenAdd`] was aimed.
    Add(PluginKind),
    /// This strip was picked up by its name, dragged over, released, or let go
    /// of. The drag itself is shared, for the reason the carry is: a drop lands
    /// on a strip that knows nothing about the one being dragged onto it.
    DragStart,
    DragEnd,
    DragOver,
    Drop,
    /// Open or dismiss this strip's removal prompt.
    ArmRemove(bool),
    /// Remove this strip, having been asked twice.
    ConfirmRemove,
    /// Open or dismiss this strip's own menu — everything about the strip that
    /// is not something a hand reaches for while a mix is running.
    OpenMenu(bool),
    ToggleMenu,
    /// Move where *this route* reads the strip it is taken from, which is a
    /// different signal from the one the meter beside it is watching.
    SetSource(Insertion),
}

/// One effect of a strip's chain, as the strip itself shows it.
///
/// Flattened out of the model rather than read from it as the rail is drawn, so
/// that it is part of the [`Look`] and a chain that has not moved is a chain
/// worth no redraw.
#[derive(Debug, Clone, PartialEq)]
struct ChainSlot {
    id: PluginId,
    kind: PluginKind,
    enabled: bool,
    /// Whether it comes after the fader, which is where the fader marker goes.
    post_fader: bool,
}

/// How a strip is taking part in drag-to-reorder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reorder {
    /// At rest, and available to be picked up by its name.
    Idle,
    /// The strip being dragged.
    Source,
    /// The strip the dragged one is over, and whose place it would take.
    Target,
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    /// Which fader this is. See [`StripTarget`]: everything else on the strip is
    /// read from the model against this.
    pub(crate) target: StripTarget,
    /// The mixer this strip is drawn in.
    ///
    /// Hiding a strip, unlocking the surface and giving the inputs section over
    /// to a bus's sends are all one *window's*, not the model's, and there is
    /// more than one mixer, so a strip that reads them has to say which mixer
    /// it is asking about. It cannot work this out: two mixers can be drawing
    /// the same fader at once.
    pub(crate) view: MixViewId,
    /// Whether the surface is live yet.
    ///
    /// The application's own answer rather than the model's (nothing is drawn
    /// against a half-stated model), so it comes down from whoever knows, which
    /// is the one thing here that is not a fact about the fader.
    #[prop_or_default]
    pub(crate) disabled: bool,
}

/// Everything a strip draws that it reads out of the model.
///
/// This is what decides a redraw. It exists because a strip is *told* almost
/// nothing: its properties barely move, so comparing them says nothing about
/// whether the fader under it has. What replaced them was a subscription, and a
/// subscription only ever says "something over here moved": a bus's own change
/// notice fires for every one of the sends feeding it, so a strip that redrew on
/// being told would redraw twenty-four times per tick of one send's fader.
///
/// So the strip reads what it would draw, compares it with what it drew last,
/// and redraws only on a difference. Everything the [`view`](Strip::view) draws
/// is in here for exactly that reason: a value read straight out of the model at
/// render time instead would be one this comparison cannot see, and the bug that
/// makes is a control that goes on showing a value that has changed, which
/// reads as the change never having been made.
///
/// What is *not* here is anything derived from [`Props`], which Yew compares
/// itself before `changed` is ever called.
#[derive(PartialEq)]
struct Look {
    /// What the strip is called: the port for an input or an output, the bus for
    /// a bus, and the *far* end for a route, which is the end the run it is
    /// drawn in is not already about.
    name: String,
    /// The colours the name is drawn with, matching the ones this port or bus
    /// carries everywhere else.
    style: Style,
    /// Both ends of the send, when this strip is one. A send is named after
    /// whichever of them is the far one, so it has to say what the pair is: the
    /// controls beneath the name are the *send's*, not either end's.
    feeds: Option<Feeds>,
    /// How many channels the target has, one meter each.
    channels: usize,
    /// Whether this strip carries MIDI, which is drawn as a flat band with no
    /// peak marker beside whatever else it carries; see `.meter.midi`.
    midi: bool,
    /// Whether it carries samples, which is drawn as the ordinary bar.
    ///
    /// **Two flags rather than one, because a channel may come to carry both.**
    /// An instrument is MIDI in and audio out, and asking "is this MIDI *or*
    /// audio" has no answer for one. Nothing produces that yet -- a port is one
    /// or the other -- so today these are always opposites, and the run above
    /// draws exactly what it drew before.
    audio: bool,
    /// Gain, mute and solo, which move together and are sent together, or `None`
    /// for a strip that rides no fader at all.
    ///
    /// **`None` is a route rather than a strip** — a bus's destination, a direct
    /// out — where everything either does to its signal has already happened by
    /// the time it gets there. The fader, the mute and the solo are removed
    /// together and not drawn inert, which is the rule every other control here
    /// follows; the rail holds the geometry, exactly as it does for the controls
    /// a DCA has not got. See [`StripTarget::control`].
    fader: Option<Fader>,
    /// Whether spectrum analysis is on for this strip's target.
    analyze: bool,
    /// Where this strip's meter and analyzer tap its signal, or `None` for a
    /// strip with nothing passing through it to be read at any point.
    ///
    /// It is set here as well as in the strip's own edit window, because it is
    /// read here: the point a meter taps is the difference between a fader that
    /// looks right and one that looks wrong, so being able to move it without
    /// leaving the surface is being able to answer that question where it is
    /// asked.
    meter: Option<Insertion>,
    /// Whether this strip has chains for a tap to sit either side of, and so
    /// whether it offers four points or the two fader-relative ones. A send has
    /// no chain of its own; see [`crate::components::insertion_toggle`].
    meter_effects: bool,
    /// Where this **route** reads the strip it is taken from, for the routes
    /// that have a choice about it.
    ///
    /// A different question from `meter` beside it, and about a different
    /// signal: that one is where this strip's own level is read, this one is
    /// which of the source strip's four points travels. A send and a direct out
    /// each have one; a bus's destination has none, because what it delivers is
    /// the finished mix and there is nothing before it to read. Everything that
    /// is not a route has none either — a strip is not taken off anything.
    source: Option<Insertion>,
    /// The target's input trim, as a linear gain, when it has one. Only an input
    /// port does: trim is the head of a capture channel strip.
    trim: Option<f32>,
    /// The target's balance, when it has one. Only a stereo target does.
    balance: Option<f32>,
    /// Which of the target's channels are inverted, when it is something that
    /// can invert them. Only an input port is: polarity sits at the head of a
    /// capture strip beside the trim, and nothing else here has a head.
    polarity: Option<Polarity>,
    /// Whether this strip is armed for recording, or `None` for one with
    /// nothing passing through it to capture.
    ///
    /// A DCA is the `None`: it carries a fader and no signal, so there is
    /// nothing to record. The button is *removed* there rather than drawn
    /// inert, which is the rule every other control on a strip follows.
    record: Option<bool>,
    /// Which ways this strip can be looked along: whether it carries the pair of
    /// buttons at all, and whether each of them has an answer.
    ///
    /// **Every channel strip carries both**, and the side with nothing on it is
    /// drawn *unavailable* rather than left out. One of the two is empty by
    /// construction for half of them — nothing inside livemix feeds an input
    /// port (what does is the graph, which has the patchbay), and an output port
    /// feeds nothing inside it — and leaving that one out moved every button
    /// beside it, so the same glyph stood in a different place on an input than
    /// on an output. A run of strips is read across by what is *where*, which is
    /// the same argument the empty chain rail is kept for, and it beats the
    /// general rule that a control a strip cannot use is removed.
    ///
    /// `None` is a strip that is not looked along at all: a **route**, which is
    /// not a channel with two sides but a link that is *where it is*, beside the
    /// strip whose routes are on show.
    ///
    /// A DCA carries the pair like any other channel, and its receiving side is
    /// its assignments: nothing flows through it, so what it has is membership
    /// rather than a wiring. Its two hints say so.
    ///
    /// Deliberately not whether that mixer is up. The routes are a window like
    /// any other and the press only ever opens one, so a light here would be a
    /// light the button it is on cannot put out.
    receives: Option<bool>,
    sends: Option<bool>,
    /// Whether this strip is linked to whatever the mixer is currently showing
    /// the sends or assignments of, when that is a question about this strip.
    ///
    /// A bus's sends ask whether the input feeds it; a DCA's ask whether it
    /// rides the strip. Both are the same gesture from the surface's point of
    /// view, so both arrive here.
    linked: Option<bool>,
    /// Whether this strip is shown in the mixer it is drawn in. `None` on a
    /// strip that is not the mixer's to hide, which is every route.
    ///
    /// **Not gated on the edit lock**, unlike everything else about the
    /// arrangement: it lives in the strip's own menu now, and a menu is already
    /// two presses from a running mix. Behind the lock as well it was four, for
    /// a decision — *stop drawing this here* — that is the ordinary reason to
    /// open the menu at all.
    shown: Option<bool>,
    /// Whether this strip can be taken off the desk entirely. See [`Look::shown`]
    /// for why this is not behind the lock either; the prompt is what guards it.
    removable: bool,
    /// How the strip takes part in drag-to-reorder, or `None` on a strip there
    /// is nowhere to move: a route stands in a run that is the model's own.
    ///
    /// **Not gated on the edit lock either.** What a drag is taken hold of is
    /// the *name band* — never the fader, never a switch — so there is no
    /// gesture here for a hand reaching for a control to start by accident, and
    /// putting two channels the right way round is not a decision that wants a
    /// mode. It is also the one arrangement edit that cannot be got wrong in a
    /// way that needs undoing: what it costs is a second drag.
    reorder: Option<Reorder>,
    /// Whether the surface this strip is on is unlocked.
    ///
    /// The rail shows where an effect could go only while it is, for the reason
    /// everything else behind that lock is behind it: it is a change nobody
    /// makes mid-mix, and the gaps opening to hold a `+` move every slot below
    /// them; on a surface that is otherwise only *read*, a rail that changes
    /// shape is a rail that cannot be read across. Dragging an effect already in
    /// the chain is not gated: that is a gesture, and it says what it is doing
    /// while it is happening.
    editing: bool,
    /// Whether the effects window for this strip's chain is open.
    plugins_open: bool,
    /// The strip's effects in signal order, already saying which side of the
    /// fader each sits on.
    chain: Vec<ChainSlot>,
    /// How many of them are engaged rather than bypassed, which is the count on
    /// the FX button.
    enabled_plugins: usize,
}

/// The two ends of a send, in signal order.
///
/// A send is drawn beside *either* of them — among what a bus receives, and
/// among what an input port sends to — so it is named after whichever is the far
/// one and has to be able to say what the pair is. Both, always: the reading
/// wanted is "web feeding main" whichever of the two words is on the band, and a
/// strip that kept only the other end would say "main feeding main" read from
/// the source's side.
#[derive(Debug, Clone, PartialEq)]
struct Feeds {
    /// Where the signal comes from, which is always an input port.
    from: String,
    /// The bus it is summed into.
    into: String,
}

impl Look {
    /// Read the whole of what this strip draws, or `None` when the thing it
    /// draws is not there.
    ///
    /// A strip outliving its target is momentary (the mixer is watching the
    /// same model and is about to stop drawing this one), so it renders nothing
    /// rather than a strip full of defaults.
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

        // **Which end of a send is the far one, read off the run it is drawn
        // in.** A send is the one route whose direction is *not* carried in its
        // target, and that is deliberate: [`StripTarget`] says which fader a
        // strip is, and the two readings are the same fader. Carrying the flow
        // there would make `ControlAddress::Strip` two different addresses for
        // one send, so a surface holding its gain would stop recognising it the
        // moment it was looked at from the other end.
        //
        // It can be read off the section precisely because a send *does* name
        // both of its ends — unlike `Direct(a, b)`, whose two ends are both
        // ports — and because every strip in a route section is built from that
        // section's own flow (`Mix::route_strips`). Anywhere else a send is
        // drawn beside the bus it feeds, which is `Flow::Receives`.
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

                // **A MIDI strip is the audio one with everything taken away
                // that has no meaning for a sequence**, and the taking away is
                // the whole of the visual difference: a strip with no fader on
                // it cannot be mistaken for one whose fader is at the bottom of
                // its travel, which is what a badge beside a full set of
                // controls would have been.
                //
                // Said as `None` in the fields that already have one rather than
                // as a branch of its own. Every one of these is optional because
                // some other strip kind already lacks it — a DCA has no trim, a
                // route has no fader, a mono port has no balance — so this is
                // the fifth strip leaning on the same mechanism rather than a
                // sixth kind beside them.
                // What the port *carries*, which is what decides the
                // controls: a MIDI strip has no trim, no polarity and no
                // analyzer, and that is a fact about samples rather than about
                // what anybody asked to be shown.
                let midi = port.signal.is_midi();

                Look {
                    name: port.name.clone(),
                    style: port.style,
                    feeds: None,
                    channels: port.kind.channels(),
                    // **The setting, not the signal.** `MidiMeter::Auto` is the
                    // signal and is what every strip that has never been told
                    // otherwise reads; `On` is a hand saying a channel carries
                    // messages that livemix has no way to see.
                    midi: port.midi.draws(port.signal),
                    // And the audio bar stays the signal's, which is why these
                    // are two flags rather than a choice: `On` adds a band to an
                    // audio port, it does not take its level away, and `Off` on
                    // a MIDI port must not grow it one it has no samples for.
                    audio: !midi,
                    // **Kept even for MIDI**, because `fader` is the strip's
                    // fader *state* — gain, mute and solo — and the mute
                    // survives: muting a MIDI path closes it, and closing it is
                    // what finishes the notes it left sounding. What a MIDI
                    // strip does not draw is the fader *widget* and the gain
                    // beside it, which is `look.midi`'s business at the point
                    // they are drawn rather than a `None` here that would take
                    // the mute with it.
                    fader: Some(port.fader),
                    // Nothing to transform, so nothing to analyse.
                    analyze: !midi && port.analyze,
                    // A tap point names where on a channel strip to read, and a
                    // MIDI strip has no strip: what arrives is what was handed
                    // over.
                    meter: (!midi).then_some(port.meter),
                    meter_effects: true,
                    // Only an input port is trimmed, and only an input has
                    // anything arriving to correct the polarity of: an output
                    // has nothing ahead of its strip. Neither is anything a
                    // sequence has.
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
                    // An input port feeds buses and output ports; an output port
                    // is fed by them. Neither has an answer on the other side —
                    // what is there is the graph, which is the patchbay's — so
                    // that button is drawn unavailable rather than left out.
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

                // **Named after the end the run is not already about.** Among
                // what a bus receives, that is the source port; among what an
                // input port sends to, it is the bus — and getting that wrong is
                // a column of identically named strips, one per bus, with
                // nothing anywhere saying which bus any of them feeds. See
                // `flow` above for why the direction is read off the section.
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
                    // The send's own signal, which is the source's, whichever
                    // end the strip is named after: what a send carries is what
                    // was tapped off the port, and the bus's width is where it
                    // is *delivered*, which the balance beside it answers for.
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
                    // **What is routed cannot add to this**, which was worth
                    // a test to find out: `Crossing::of` voids a pairing whose
                    // two ends carry different signals, so every port fed into
                    // a bus already carries what the bus does. A rule reading
                    // `bus.inputs` for a MIDI port is dead code that looks
                    // alive. See `routing::a_midi_source_and_an_audio_bus_do_not_join`.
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
                    // **A bus is the one strip where both have an answer.** It is
                    // a mix, so it sits between two sets of strips by
                    // definition: the sends summed into it, and the outputs the
                    // finished mix is delivered to.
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
                    // Nothing flows through a DCA, so the strips under it are
                    // neither what feeds it nor what it feeds: it has one
                    // reading where every other channel has two, and it is the
                    // receiving side, which is where "what is on the other end
                    // of this" has always been asked. The other is drawn
                    // unavailable rather than left out, like every other side
                    // with no answer, so a DCA is the same shape as the strips
                    // beside it.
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
            // **The two routes, which are one shape.** A link named after the
            // strip at the far end of it, metered there because that is where the
            // signal it carries actually is, riding *that* strip's fader because
            // the link has none of its own, and made or broken by the one button
            // it carries.
            //
            // The far end is [`Flow`]'s to say. What differs between the two
            // arms is only which map the assignment is read out of — a bus's
            // destinations, and an input port's own direct outs.
            StripTarget::BusOut(bus_id, port_id, flow) => {
                let buses = global.buses().borrow();
                let bus = buses.get(&bus_id)?;
                let ports = global.ports().borrow();
                let to = ports.get(&port_id)?;

                let (name, style, channels, fader) = match flow {
                    Flow::Sends => (to.name.clone(), to.style, to.kind.channels(), to.fader),
                    Flow::Receives => (bus.name.clone(), bus.style, bus.kind.channels(), bus.fader),
                };

                // **The bus's, and the two ends still carry the same signal**
                // — the matrix will not join two that do not — but the
                // *setting* is one strip's and not the route's, so this says
                // which of the two it reads rather than leaving it to either.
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
                    // **The one route with no tap.** What a destination is
                    // handed is the finished mix — past the bus fader and both
                    // of its chains — and the mixer overwrites the earlier
                    // points in place as it goes, so there is nothing before it
                    // left to read.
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
                    // A destination with no assignment at all is not routed. It
                    // is drawn all the same while the wiring is being changed,
                    // which is what the link button beside it is for — the same
                    // reading an unrouted send gets.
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
                    // The far end's own; see [`StripTarget::control`]. Read from
                    // the source's side that is the destination port's master,
                    // and from the destination's it is the source strip's fader,
                    // which is what `deliver_direct` actually folds in.
                    fader: Some(far.fader),
                    analyze: false,
                    meter: None,
                    meter_effects: false,
                    // Where it reads the source strip, which is `from` whichever
                    // end this is being read from: a link is taken off one place
                    // and delivered to another, and only the taking has a point
                    // to choose.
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

        // What every strip answers the same way, said once rather than four
        // times: whether this view draws it, how it is taking part in a drag,
        // and what is in its rail.
        // **Neither is asked of a route.** A route is not hidden from a view and
        // it is not dragged into a different place: it is *where it is*, beside
        // the strip whose sends or receives are on show, and there is nothing on
        // the surface for it to be moved among.
        // A send read from its *source's* side is as much a route as the other
        // two: it stands in a bus's place, and it is keyed on the
        // port — which there is the very strip the whole section is about, so
        // the eye would hide it from the mixer it is not in and the bin would
        // take it off the desk. `flow` is `Receives` for everything that is not
        // a send, so this reads as the one extra case it is.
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
    /// What the mixers are showing and which of them are unlocked, plus the two
    /// pieces of transient state the surface shares with its strips: which
    /// sends are on show, and what a drag is carrying.
    view: MixView,
    _view_handle: ContextHandle<MixView>,
    windows: OpenWindows,
    _windows_handle: ContextHandle<OpenWindows>,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
    /// What is being carried, anywhere on the surface, and which of *this*
    /// rail's gaps it is over.
    ///
    /// The carry is shared because a drop lands on the destination and only the
    /// source knows what was picked up; see [`Carry`]. What it is over stays
    /// here, because the pointer is over one rail and that is the only one with
    /// anything to redraw.
    carry: Carry,
    _carry_handle: ContextHandle<Carry>,
    /// What this strip watches in the model. Held because dropping a listener is
    /// how you stop watching, and filtered before anything is rebuilt: a change
    /// naming a port this strip has nothing to do with is not this strip's.
    _ports: Listener<Change<PortId>>,
    _buses: Listener<Change<BusId>>,
    _dcas: Listener<Change<DcaId>>,
    _plugins: Listener<Change<ChainHost>>,
    /// What livemix is waiting to learn a MIDI mapping onto, which is a fact
    /// about a *control* rather than about this strip — so it is unfiltered,
    /// unlike the four above. One control at a time is armed, so it fires twice
    /// a gesture at most, and a strip that did not watch it would draw the
    /// control somebody just armed exactly as it drew it before. See
    /// `Block::address`.
    _midi_learn: Listener<()>,
    /// Everything this strip draws, as it last drew it. `None` for a strip whose
    /// target has gone.
    look: Option<Look>,
    /// The fader position under the hand. It answers to the pointer first and
    /// to the server second; see [`Knob`]. The knobs beside it own theirs the
    /// same way, so there is nothing of theirs here.
    gain: Knob<u32>,
    chain_over: Option<Over>,
    /// The gap an effect is being picked for, and the element the menu hangs
    /// off: one anchor, because one gap is ever being added to and the ref is
    /// on that gap for as long as that holds. Local for the same reason the
    /// removal prompt is: the menu belongs to *this* strip's own rail.
    chain_add: Option<(Insertion, u32)>,
    add_anchor: NodeRef,
    /// Whether this strip is asking whether to remove it. Local, and the prompt
    /// is drawn here too, because it hangs off *this* strip's own button: a
    /// menu owned by the surface would need a handle on every button on it to
    /// know where to put itself.
    confirm_remove: bool,
    remove_anchor: NodeRef,
    /// Whether this strip's menu is up, and the button it hangs off.
    ///
    /// Local for the same reason the removal prompt is: it belongs to *this*
    /// strip's own button, and nothing outside the strip can say where that is.
    menu_open: bool,
    menu_anchor: NodeRef,
    /// Every press on this strip that is the same press whatever the strip is
    /// showing, made once.
    presses: Presses,
}

/// The presses a strip carries that do not depend on anything it draws.
///
/// **A callback closing over nothing is the same callback on every render**, so
/// building one in `view` is an allocation per button per render, and a strip
/// carries a dozen of them. A fader under the hand re-renders on every pointer
/// event, and rebuilt the lot each time to say what it had already said.
///
/// It is also why the messages behind these say *toggle* rather than carrying
/// the value they would set: a callback holding `!mute` has to be rebuilt the
/// moment the mute moves, which is exactly the render this exists to keep
/// cheap. What the value is at the moment of the press is the model's answer,
/// and `update` is where the model is to hand.
///
/// The presses that are *not* here are the ones naming something in a run: an
/// effect in the rail, a gap between two of them, one channel's polarity. Those
/// close over an identifier and are as many as the run is long, so they are
/// built where the run is walked.
struct Presses {
    /// The fader, which reports the position it has been moved to; the gestures
    /// that reach it — the drag, the wheel, the modifier snaps, the keyboard —
    /// are [`Slider`]'s own, and are the same on every surface that draws one.
    set_gain: Callback<i32>,
    /// The position readout beside it, which is a press back to unity.
    unary: Callback<MouseEvent>,
    /// The two knobs, which report a position rather than a change.
    trim: Callback<i32>,
    balance: Callback<i32>,
    /// The buttons, in the order they are drawn.
    link: Callback<MouseEvent>,
    shown: Callback<MouseEvent>,
    arm_remove: Callback<MouseEvent>,
    dismiss_remove: Callback<()>,
    confirm_remove: Callback<()>,
    config: Callback<MouseEvent>,
    routes: Callback<MouseEvent>,
    rules: Callback<MouseEvent>,
    raw: Callback<MouseEvent>,
    /// The two directions a strip is looked along: what feeds it, and what it
    /// feeds. Made here rather than per render for the reason every other press
    /// is; see [`Presses`].
    receives: Callback<MouseEvent>,
    sends: Callback<MouseEvent>,
    plugins: Callback<MouseEvent>,
    mute: Callback<MouseEvent>,
    solo: Callback<MouseEvent>,
    analyze: Callback<MouseEvent>,
    record: Callback<MouseEvent>,
    /// The strip's own menu: the button that opens it, and its dismissal.
    menu: Callback<MouseEvent>,
    close_menu: Callback<()>,
    /// The two tap points the menu holds, each reporting the point it was moved
    /// to. Separate because they are separate questions: where this strip's own
    /// level is *read*, and where a route takes the strip it hangs off.
    set_meter: Callback<Insertion>,
    set_source: Callback<Insertion>,
    /// The strip's own drag, by its name band, and the rail's end-of-drag.
    drag_start: Callback<DragEvent>,
    drag_end: Callback<DragEvent>,
    drag_over: Callback<DragEvent>,
    drop: Callback<DragEvent>,
    chain_drag_end: Callback<DragEvent>,
    /// The effect picker: what it answers with, and giving it up.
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
            routes: link.callback(|_: MouseEvent| Msg::OpenRoutes),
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
    /// Read what this strip draws again, reporting whether anything came out
    /// different.
    ///
    /// The fader is *offered* the model's gain rather than given it: it answers
    /// to the pointer first, and an echo of somewhere it has already been is
    /// worth nothing to a knob that is still being turned.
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
    ///
    /// Read back out of the model rather than remembered from the last render,
    /// because that is the only record of where the other two were left: a
    /// coalesced re-broadcast is attributed and dropped by whoever asked, so the
    /// local copy is what a press of solo has to restate the gain from.
    /// A strip with no fader sends nothing: there is no control to move, which
    /// is why the fader, the mute and the solo are not drawn on one either.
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
        // against this strip when the notification arrives rather than here:
        // which of them matter depends on the section the strip is drawn in, and
        // that moves.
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
            // Unconditionally, and without rereading: what moved is not in the
            // model this strip compares against. `Look` holds what a strip is
            // *worth*, and being armed is not one of those things — it is a fact
            // about the desk that this strip happens to draw.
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

                // **A press that opens a window takes the menu with it.** The
                // menu is a popover over the workspace, and the window it just
                // asked for is behind it; leaving it up is one press standing
                // between a hand and the thing it asked to see. The settings the
                // menu holds are the other way round — a polarity flipped per
                // channel, a knob turned — so those leave it standing.
                self.menu_open = false;
                true
            }
            Msg::OpenRoutes => {
                // Opens rather than toggles: pressing it on a different strip is
                // asking to see that strip's wiring, and a window already up on
                // another strip's is not an answer to that.
                if let Some(window) = target.routes() {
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
            // A mixer of its own, opened beside the surface, rather than this
            // mixer's inputs section given over to it.
            //
            // The section was the console gesture (the same hands that were on
            // the inputs are now on what each of them sends), and it cost the
            // thing it was imitating: a desk shows you the sends *and* the
            // inputs, and a section that has to be handed back is one you cannot
            // work either side of. As a panel in the left dock both are on
            // screen at once, and closing it takes nothing away.
            //
            // The view is made before the window is opened, because the window
            // is named after the view; see `MixView::sends_view`.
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
            let block = Block::new(
                "shown",
                "strip-shown",
                self.l10n.text(if shown {
                    "strip-hide-hint"
                } else {
                    "strip-show-hint"
                }),
            )
            .icon(if shown { "eye" } else { "eye-slash" })
            .pressed(shown)
            .onclick(presses.shown.clone());

            // The eye of a hidden strip carries the warning colour itself rather
            // than the block being tinted: the strip beside it is already faded,
            // and tinting the button too would read as the button being the
            // thing that is wrong.
            let block = if shown { block } else { block.extra("hidden") };

            named(block, self.l10n.text("strip-shown-name"))
        });

        // Taking the strip off the desk.
        //
        // **Last in the menu and on its own.** It was a bin at the top of the
        // column, one row above the name and two above the mutes, which is the
        // one press here that cannot be pressed again to undo it sitting where
        // the hand is already working. The menu is a press away, the row is
        // separated from everything above it, and the prompt still says what it
        // costs; see [`Confirm`].
        //
        // Not behind the edit lock: what guards it is the prompt, which is a
        // better guard than a mode — see [`Look::removable`].
        let remove = look.removable.then(|| {
            named(
                Block::new(
                    "remove",
                    "strip-remove",
                    self.l10n
                        .msg("strip-remove-hint", &args([("name", look.name.as_str())])),
                )
                .icon("trash")
                .active(self.confirm_remove)
                .anchor(self.remove_anchor.clone())
                .onclick(presses.arm_remove.clone()),
                self.l10n.text("strip-remove"),
            )
        });

        // **What the strip *is* and where it is *wired*.** Both open a window
        // about this strip, so they are read together and drawn together.
        //
        // Both carry their name here, where on the strip they were a pair of
        // bare glyphs: they live in the menu now, and a menu has the room to say
        // which button is which. Same argument `components::TapSelect` makes for
        // carrying its label in a form — the strip's rail is one control wide
        // and nothing else is.
        //
        // The cog is the same icon the settings window is opened with, so "this
        // opens settings" looks the same wherever it appears. The routes button
        // wears the icon of the window it opens (an input's own patchbay, an
        // output's, or the routing matrix for a bus), because a button and the
        // thing it produces wearing different pictures is the button lying about
        // itself.
        let config = named(
            Block::new("config", "config", self.l10n.text("strip-config"))
                .icon("adjustments-vertical")
                .onclick(presses.config.clone()),
            self.l10n.text("strip-config-name"),
        );

        let routes = target.routes().map(|window| {
            named(
                Block::new("routes", "routes", self.l10n.text("strip-routes"))
                    .icon(window.icon())
                    .onclick(presses.routes.clone()),
                self.l10n.text("strip-routes-name"),
            )
        });

        // **And the rules behind those links**, directly under the button that
        // shows the links themselves — which is the only thing they are two of
        // rather than one: what a port is wired to *now*, and what it asks to be
        // wired to. A rule outlives the device it names, so the case that most
        // wants it is exactly the one where the patchbay has nothing to show,
        // and reaching it meant opening the patchbay anyway and finding the
        // button in it.
        //
        // The icon is the rules window's own, like every other button here that
        // opens something: a button and the thing it produces wearing different
        // pictures is the button lying about itself.
        let rules = target.rules().map(|window| {
            named(
                Block::new("rules", "rules", self.l10n.text("strip-rules"))
                    .icon(window.icon())
                    .onclick(presses.rules.clone()),
                self.l10n.text("strip-rules-name"),
            )
        });

        // **And what livemix has written down about it.** Last of the run, and
        // the one that is not about the mix at all: the three above open what the
        // strip *is* and where it is wired, and this opens the rows those are
        // stored as. It is the press to reach for when the surface and the
        // database appear to disagree, which is why it is beside them rather
        // than somewhere only a developer would look.
        let raw = {
            let window = WindowKind::Raw(target.raw());

            named(
                Block::new("raw", "raw", self.l10n.text("strip-raw"))
                    .icon(window.icon())
                    .onclick(presses.raw.clone()),
                self.l10n.text("strip-raw-name"),
            )
        };

        // **What is on the other end of this strip, either way.** What feeds it
        // and what it feeds are the same question asked in two directions, so
        // they are the same press twice, opened into a mixer of its own. The
        // arrows say which is which and say it the way the signal travels: *in*
        // on the left, *out* on the right, which is the same reading the
        // patchbay's two docks give.
        //
        // Every channel strip carries both, and the side with no answer is
        // *unavailable* rather than left out, which is where this parts company
        // with every other control here; see [`Look::receives`] for why. Each
        // then says what it would open, or why it cannot, in its own hint — a
        // button that is drawn and does nothing has to be able to say so.
        //
        // **One sentence for all six readings.** Every hint here is "a mixer of
        // what feeds this / what this feeds", and every refusal is "there is
        // nothing inside livemix on that side; the patchbay is where it is". A
        // DCA is the one that is neither fed nor feeding — what it has is the
        // strips it rides — so it says *that* in the same shape rather than
        // being described as a bus.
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

            named(
                Block::new("receives", "receives", title)
                    .icon("arrow-right-end-on-rectangle")
                    .unavailable(!enabled)
                    .onclick(presses.receives.clone()),
                name,
            )
        });

        let sends = look.sends.map(|enabled| {
            let title = self.l10n.text(match (target, enabled) {
                (_, true) => "strip-sends-show",
                (StripTarget::Dca(_), false) => "strip-sends-none-dca",
                (_, false) => "strip-sends-none",
            });

            named(
                Block::new("sends", "sends", title)
                    .icon("arrow-right-start-on-rectangle")
                    .unavailable(!enabled)
                    .onclick(presses.sends.clone()),
                self.l10n.text("strip-sends-name"),
            )
        });

        // A fader with no chain host has no inserts to open: a bus route is a
        // signal passing through, not somewhere processing can sit. Nor is a
        // MIDI strip: every effect livemix has runs over samples, and a chain on
        // a sequence would be a rail nothing could ever be put in.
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

        // Mute and solo are one decision each and are read as a pair, so they
        // sit as a pair, initialled.
        // Each says which control it is, which is the whole of what a button
        // needs to do to be addressable: the right-click menu walks up from
        // whatever was pressed and reads it off. See `components::ControlMenu`.
        //
        // **Both go with the fader**, which is what makes them an `Option`: a
        // route has none of the three, and a control that cannot act is removed
        // rather than drawn inert. See [`Look::fader`].
        // A MIDI strip keeps the mute and loses the solo: muting closes the path,
        // which means something, while soloing is *listening to one thing* and
        // there is nothing to listen to. So the pair is not always a pair.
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

        // Arming, on a **row of its own** under mute and solo.
        //
        // Those two are a pair — one question about this strip's signal asked
        // two ways, initialled alike and read together — and a third button
        // sharing their line made it a run of three across a strip sixty-four
        // pixels wide, where two barely fit. A row divides its line equally
        // (`components::row`), so what the third one cost was a third of each of
        // them.
        //
        // And it is not one of the pair: this is the one switch here whose
        // consequence is a file rather than a sound, which is also why it is
        // drawn as a circle among two letters and tinted in neither of their
        // colours. Absent on a strip with nothing to capture, which is the rule
        // every other control here follows.
        let record = look.record.map(|record| {
            Block::new("record", "record", self.l10n.text("strip-record"))
                // The record circle, not a letter, even though mute and solo
                // above it are initialled: a picture among two letters reads as
                // a different kind of control, which is the point.
                //
                // It also has to be this. A control surface already draws it as
                // a record circle (`control.rs`), and the whole claim a surface
                // makes is that the cell and the strip's button are one control
                // rather than two pictures of one value.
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

        // The analyzer reads what the meter beside the fader reads, so its
        // toggle sits under them rather than up among the controls that shape
        // the signal on the way in. A strip nothing passes through keeps it,
        // unpressable, because the meter beside it is kept for the same reason.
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

        // Where the meter and the analyzer beside it read. A strip with nothing
        // passing through it has no point to place, so the row is absent rather
        // than there and inert, the same rule every other control on a strip
        // follows.
        //
        // **`TapSelect`, because this is a setting now.** It was the glyph
        // alone, which is what a tap point is *on a strip* — the rail is one
        // control wide. In the menu there is room for the point's name beside
        // its picture, which is the shape a tap point already takes in the edit
        // window and on the solo page, down to the menu the caret opens. It
        // carries the strip's address all the same, so a surface can still take
        // the tap for its own.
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

        // **Where the route itself reads**, which is the other tap on a strip
        // like this and a different question from the one above: that one is
        // where this strip's own level is *read*, this one is which of the
        // source strip's four points actually travels. Same widget, same glyph
        // and same menu, because it is the same four points — and a second
        // vocabulary for one set of points is two pictures of one thing.
        //
        // Always the four, never the fader-relative two: a route reads a
        // *strip*, and a strip has chains whatever the route hanging off it has.
        //
        // Only a route has one, and only a route with a choice: a bus's
        // destination is handed the finished mix.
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

        // **A route's two taps stand on its own rail**, and not only behind its
        // menu.
        //
        // Only a route's: everything else on a desk is a strip whose tap is set
        // once and left, which is what the menu is for. A route is not that —
        // where it reads decides what actually travels, so a send taken from
        // before a take is played in carries the strip without it, and the
        // symptom is a bus that is silent while the strip's own meter moves.
        // Behind a menu, on a strip drawn only in a run of routes, that is a
        // control nobody finds.
        //
        // Both of them, because side by side is what says they are different
        // questions: one is where this route's own level is read, the other is
        // which point of the source travels. The glyph alone, which is what a
        // tap on a rail has always been — the menu is where it carries its name.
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

        // What a strip's signal runs through, in the order it runs through it.
        // Always on show: an effect nobody can see is one nobody remembers is
        // on, and the count on the FX button says how many without saying
        // which.
        let chain = if let Some(host) = target.host().filter(|_| !look.midi) {
            // The one being carried, if it came out of *this* rail. A copy is
            // not taken out of anything, so nothing is dimmed for one.
            let carried = self.carry.get();
            let lifted = carried.filter(|c| c.from == host).map(|c| c.plugin_id);

            let slot = |plugin: &ChainSlot| {
                let id = plugin.id;
                let enabled = plugin.enabled;

                // The power button is the whole of what a click on it means, so
                // it does not also select the effect it belongs to.
                //
                // It carries the effect and not the state to set it to, like
                // every other toggle here: what the state *is* belongs to the
                // model, and a press that carried it would be rebuilt every
                // time the chain moved.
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
                    // A drag that carries nothing never starts in Firefox.
                    // `copyMove` rather than `move`, because holding shift over
                    // a gap is what turns this into a copy and the browser will
                    // not offer an effect the drag did not allow.
                    if let Some(transfer) = event.data_transfer() {
                        transfer.set_effect_allowed("copyMove");
                        _ = transfer.set_data("text/plain", "effect");
                    }

                    Msg::ChainDragStart(id)
                });

                let ondragend = presses.chain_drag_end.clone();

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
                        <button type="button" class="chain-power icon power" onclick={onpower} />
                        <span class="chain-name">{plugin.kind.tag()}</span>
                    </chain-slot>
                }
            };

            // One addressable gap in the rail. Closed to a hairline until
            // something is being carried, then opening under the pointer, the
            // same gesture the editor's chain uses, in the width a strip has.
            //
            // It is also where an effect is *added*, which is the same fact
            // about the chain said twice and so the same element, at one size,
            // whichever of the two is going on. There is no separate add
            // control on a strip and no room for one: this is a column a few
            // characters wide with a fader under it.
            //
            // What reveals it is a *mode*, never a hover: the gaps opening move
            // every slot below them, and a rail that changes shape under the
            // pointer is one the eye cannot follow. The mode here is the
            // surface's own lock; see `Look::editing`.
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

            // The fader is drawn where it sits in the signal, so a chain reads
            // top to bottom as the audio runs through it. A route has no chain
            // to sit in the middle of, and the rail is then just the marker,
            // which is still true, and still leaves every strip on the surface
            // with its fader at the same height.
            let fader = html! {
                <chain-slot class="chain-fader" title={self.l10n.text("strip-chain-fader-hint")}>
                    <span class="icon adjustments-vertical" />
                    <span class="chain-name">{self.l10n.text("strip-chain-fader")}</span>
                </chain-slot>
            };

            // Each side of the fader is its own run, and a gap either end of
            // every slot in it: dropping into the gap below the last pre-fader
            // slot and into the one above the first post-fader slot are two
            // different moves, so the fader has one on each side of it.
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
            // A strip with nowhere to put an effect still has the rail, empty.
            // It is what takes up the room the controls this strip does not
            // have would otherwise have filled, so a DCA beside a port ends up
            // with its fader at the same height rather than riding six pixels
            // above it. It offers no gaps, because there is nothing to drop
            // into and nothing to add to.
            html! { <chain class="empty" /> }
        };

        let classes = classes!(match look.reorder {
            Some(Reorder::Source) => Some("dragging"),
            Some(Reorder::Target) => Some("drop-target"),
            Some(Reorder::Idle) | None => None,
        });

        // One name per strip, and it is the name of the thing being worked: the
        // port for an input or an output, the bus for a bus strip, and the far
        // end for a route. A send is the one case where the name alone is
        // ambiguous — it is a fader belonging to neither of the strips it names
        // — so that one is marked and its hint spells the whole route out, the
        // same way round whichever end it is standing at.
        //
        // The name doubles as the strip's drag handle. It is the one part of a
        // strip that is not itself a control, so a drag started here cannot be
        // confused with a drag of the fader or a knob.
        let name_band = {
            let name = look.name.clone();

            let mut title = match &look.feeds {
                Some(feeds) => self.l10n.msg(
                    "strip-name-feeding",
                    &args([("name", feeds.from.as_str()), ("bus", feeds.into.as_str())]),
                ),
                None => name.clone(),
            };

            // Only where there is somewhere to move to, so the name offers it
            // exactly when it is a handle. Not the lock's: a drag is taken hold
            // of by the name band and never by a control, so there is nothing
            // here for a hand reaching for a fader to start by accident.
            let movable = look.reorder.is_some();

            if movable {
                title.push_str(&self.l10n.text("strip-name-drag"));
            }

            // The transfer carries a word rather than this strip's name: a drag
            // that carries nothing never starts in Firefox, and that is the
            // whole of what it is for. What is being dragged is resolved from
            // what the surface knows (`MixView::drag`), so nothing reads it
            // back, and a payload that named the strip would be one more thing
            // rebuilt every time a strip is renamed. See [`Presses`].
            let ondragstart = presses.drag_start.clone();
            let ondragend = presses.drag_end.clone();

            html! {
                // The whole strip rather than a channel of it: this names what
                // the fader below moves, and a stereo strip's two meters are
                // beside that fader. A DCA answers `SampleSource::None` here,
                // which is the one band in the application with no meter; see
                // `components::Channel`.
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

                    // **One glyph, because the absence has already said it.**
                    // What tells a MIDI strip apart is that it has no fader, no
                    // trim and no rail; this is only so that a channel sitting
                    // idle — nothing passing, nothing lit — still says what it
                    // is. Drawn in the channel's own colour like every other
                    // glyph standing on a coloured strip (`1963d98`).
                    if look.midi {
                        <span class="icon musical-note" style={look.style.icon_style()} />
                    }

                    // **A strip is sixty-four pixels wide and a name is as long
                    // as it is.** Six characters fit at the size everything else
                    // on the strip is set in, which is "main" and "input1" and
                    // very little else somebody would actually call a channel,
                    // so a longer name was simply cut off — and a run of strips
                    // whose names all end at the same clip is a run with no
                    // names on it. It is set smaller instead, down to a floor,
                    // and only what is past *that* is clipped.
                    //
                    // The length crosses as a custom property and the rule stays
                    // in the stylesheet, where the width it is being fitted into
                    // already lives; see `components::name_length`.
                    <span style={name_length(&name)}>{name.clone()}</span>
                </Channel>
            }
        };

        // A strip is a drop target over its whole area, not just its handle:
        // the name is a small thing to aim a drag at, and the strip beneath it
        // is unambiguously the place being pointed to. A strip that cannot be
        // reordered takes no listeners at all, so the browser refuses a drop on
        // it rather than swallowing one; and neither does *any* strip while an
        // effect is in the air, since carrying one across the surface would
        // otherwise read as an offer to move whatever strip it passed over.
        // That is every strip rather than only the rail it came from, which is
        // the whole point of the effect being able to leave its own strip.
        let (ondragover, ondrop) = match look.reorder.filter(|_| !self.carry.is_carrying()) {
            Some(_) => (Some(presses.drag_over.clone()), Some(presses.drop.clone())),
            None => (None, None),
        };

        // Pressing the readout and double-clicking the fader are the same
        // gesture: put it back to unity. The fader carries it because that is
        // where the hand already is, and because every other console offers it
        // there — it is [`Slider`]'s `detent` now, which is where a shift-press
        // lands too. The first click of the pair has moved the fader by then, so
        // what the second one undoes is its own overshoot as much as the
        // original position.
        let unary_gain = presses.unary.clone();
        // The number alone: the unit is on the fader's own scale an inch below,
        // and there are two readings on this line now. See `>readouts` in
        // `style/_mix.scss`, and the hints that say which is which.
        let gain_display =
            gain::to_db(gain::to_gain(self.gain.get(), gain::FADER_STEPS)).to_string();

        // Trim exists only at the head of an input port's strip, and balance
        // only where there are two channels to sit between. A knob that does not
        // apply is not drawn: see `StripTarget::signal` for why alignment is the
        // rail's job rather than every control's.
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

        // One button per channel, above the trim, because polarity is the other
        // half of the head of the strip: both are corrections applied to the
        // signal as it arrives, ahead of the meter and of every route.
        //
        // One per channel rather than one for the port, because that is the
        // case the switch exists for (two mics on one source, one of them
        // arriving from a preamp that disagrees), and a pair flipped together
        // is the same pair.
        //
        // The glyph is the state rather than a lamp beside it: a circle with a
        // line through it for a channel that is being inverted, and one with a
        // level row of dots for one passing straight through. Read across a
        // surface, that is a shape per channel rather than a lit/unlit pair to
        // tell apart.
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
                    <div class="menu-list">
                        {row([config])}
                        {row(routes)}
                        {row(rules)}
                        {row(receives)}
                        {row(sends)}
                        {row([raw])}
                    </div>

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
                        <div class="menu-field">
                            <span class="form-hint">
                                {self.l10n.text("strip-polarity-title")}
                            </span>
                            {row(polarity)}
                        </div>
                    }

                    // Whichever of the two this strip has: an input port is
                    // trimmed, a stereo one is balanced, a stereo bus is balanced
                    // and not trimmed. The heading holds for any of the three,
                    // which is why it is not *Trim and balance* — and why it does
                    // not restate the labels on the knobs themselves.
                    if knobs.is_some() {
                        <div class="menu-field">
                            <span class="form-hint">
                                {self.l10n.text("strip-levels-title")}
                            </span>
                            {knobs}
                        </div>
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
                        <div class="menu-field">
                            <span class="form-hint">
                                {self.l10n.text("strip-meter-tap-title")}
                            </span>
                            {meter}
                        </div>
                    }

                    if source.is_some() {
                        <div class="menu-field">
                            <span class="form-hint">
                                {self.l10n.text("strip-source-tap-heading")}
                            </span>
                            {source}
                        </div>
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
                        <div class="menu-list">
                            {row(visibility.into_iter().chain(remove))}
                        </div>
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

                        // The marker's own value. Its own component because the
                        // marker is ballistics and only exists between frames;
                        // see [`PeakReadout`], which is also why the strip does
                        // not re-render to carry it.
                        // Dimmed on a strip with nothing passing through it,
                        // exactly as the meter below is: this is that meter's
                        // marker said as a number, and a reading is kept where a
                        // control would be removed.
                        <PeakReadout
                            sample_source={target.sample()}
                            class={classes!((!signal).then_some("unavailable"))}
                            title={self.l10n.text("strip-peak")} />
                    </readouts>
                }

                <controls>
                    // **Every meter together on one side of the fader, in
                    // channel order.** A stereo strip used to put one either side, which
                    // made the pair a frame around the fader rather than a
                    // reading: two channels are read *against each other* — is
                    // the left louder, is one of them dead — and two bars with a
                    // fader between them cannot be compared at a glance. Side by
                    // side they can.
                    //
                    // They stay whatever is passing through the strip, dimmed. A
                    // meter is a reading rather than a control: removing it would
                    // take the fader's own scale with it, and a fader is read
                    // against its meter.
                    // **The run decides which bars there are; a bar does not
                    // decide what it is instead.** `midi` used to recolour the
                    // one bar, which reads the same as drawing a MIDI meter only
                    // while a channel can be one thing or the other. A channel
                    // that carried both -- an instrument, MIDI in and audio out
                    // -- had nowhere to put the second bar, and finding that out
                    // after the instrument role landed would be a rewrite of
                    // this run in three views at once.
                    //
                    // **A yellow bar only where there is no audio**, which is
                    // what the user settled: an audio bar with a silent grey
                    // twin beside it would be reporting a level that does not
                    // exist. So today's output is unchanged -- a port is audio or
                    // MIDI and never both -- and the shape is ready for the one
                    // that is.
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

                    // The one fader, drawn to whatever room the group has;
                    // see [`Slider`]. What a strip says about it is only which
                    // travel it is on — the drag, the wheel, the modifier snaps
                    // and the scale are the control's own, so a fader here and
                    // the same fader on a control surface are one control and
                    // not two drawings of one number.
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

                // The bottom row: what is analyzed. Where a strip that is not a
                // route reads from is one press further in, on the menu, because
                // it is a point set once and left where a strip's own controls
                // are the ones a hand goes to while a mix is running.
                // Nothing to transform, so nothing to analyse: a spectrum of a
                // note-on is not a picture of anything.
                if !look.midi {
                    {row([analyze])}
                }
            </strip>

            // The prompt is armed from a row *inside* the menu now, so both are
            // up at once. Both are drawn through the portal at the root of the
            // document rather than where they are written, which is what keeps
            // the question reachable over the menu that asked it; see
            // `mixer::removing_a_strip_is_asked_about_from_its_menu`.
            {confirm}
            {strip_menu}
            </>
        }
    }
}

/// The same block, carrying its name beside its glyph.
///
/// **A strip's rail is one control wide and a menu is not.** On the strip a
/// button is its picture and nothing else, because eight of them have to fit
/// across a fader; in the menu the same button has a line to itself and can say
/// what it is. It is the argument [`TapSelect`] already makes about a tap point
/// in a form, said once here for the buttons that moved off the strip with it.
///
/// [`Block::fill`] is what makes the name take the line: the glyph keeps the
/// square every icon-only button in the application is, and the word takes the
/// rest. See `row-fitted` in `style/_controls.scss`.
fn named(block: Block, name: AttrValue) -> Block {
    block
        .body(html! { <span class="fill">{name}</span> })
        .fill()
}
