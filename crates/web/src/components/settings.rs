//! The settings window: everything about livemix that is a setting rather than
//! a mix.
//!
//! These were three dialogs, one per indicator in the toolbar, which meant a
//! setting could only be changed with the surface it acts on hidden behind it:
//! the wrong way round for meter ballistics, whose whole effect is on meters
//! that the dialog was covering. As a window they sit beside the mixer instead,
//! and stay open while it is being worked on.
//!
//! Which page is showing is part of the layout rather than of this component,
//! and so belongs to the session like the windows themselves do: two people
//! looking through one session are looking at the same page. That is also why
//! it is [`Props::tab`] and [`Props::ontab`] rather than local state: nothing
//! here decides what it is showing, it is told.
//!
//! The pages are otherwise controlled in the same way the dialogs were: a
//! change is sent, and what is drawn is whatever comes back. Autostart is the
//! exception, and not by choice: it is a desktop entry the session's own
//! startup settings can change just as readily, so what was asked for and what
//! is true are not the same thing until the platform has agreed.

use std::mem;
use std::rc::Rc;

use api::{Direction, GraphConfig, Insertion, SoloConfig, SoloMode, SoloRouting};
use musli::{Decode, Encode};
use wasm_bindgen::UnwrapThrowExt;
use web_sys::HtmlInputElement;
use yew::prelude::*;

/// The port livemix offers to take datagrams on when somebody turns them on.
///
/// **The same number every time**, and next to the default web port so that the
/// two read as one machine's pair. A port the operating system picked would be a
/// firewall rule that stopped working at the next restart, which is the one thing
/// this setting exists to let somebody write.
///
/// The starting point rather than the only answer: a machine that already has
/// this number spoken for needs to be able to say so, so the page offers it as
/// a default and lets it be typed over.
const DATAGRAM_PORT: u16 = 8141;

/// The depths the page offers, which is not every number it could hold.
///
/// A few, because what somebody is choosing is a *feel* rather than a quantity —
/// none, a little, a lot — and a field where any number can be typed is a field
/// where the answer to "what should this be" is "try some". The row holds
/// whatever it is given; this is what a press can reach.
const JITTER_DEPTHS: [u32; 4] = [0, 2, 4, 8];

use crate::Global;
use crate::components::ballistics::{Attack, PeakHold, Release};
use crate::components::clock::{BufferSizes, frames, hz, latency_ms, limits};
use crate::components::meter::{Headroom, MeterConfig, Silence};
use crate::components::mix_view::MixView;
use crate::components::{
    AddressMenu, AnalyzerConfig, AnalyzerRange, AnalyzerScheme, AnalyzerSettings, Choice, Note,
    NumberField, Select, Switch, TapSelect, TextInput, form, include_current,
};
use crate::l10n::{L10n, args};
use crate::state::GlobalAutostart;
use crate::state::Listener;
use crate::theme::{Theme, ThemeConfig};
use crate::ui::{Help, SizeWatch};

/// Which page of the settings window is showing.
///
/// Stored in the layout, so a variant a client does not recognize would cost it
/// the whole arrangement of its windows. It is read with `#[musli(default)]`
/// against a page every build has, which makes an unknown page land on the
/// first one rather than on nothing.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub(crate) enum SettingsTab {
    /// How every meter on the surface moves.
    #[default]
    Meters,
    /// How far every analyzer reads, and what its levels are coloured on.
    Analyzer,
    /// Which audio stack livemix runs on, and what its buffers are doing.
    ///
    /// **One page, because the backend decides what the rest of it means.** They
    /// were two, on the argument that a choice which reframes a page cannot be a
    /// row buried at the bottom of it — which is true, and is an argument for
    /// reading them together rather than for putting a tab between them. Which
    /// stack is running and what that makes the block size are one thing to know,
    /// and a reader who arrived at the second without the first found a page that
    /// had changed its own words underneath them.
    ///
    /// So the buffers are a *section* of this page, headed in the running
    /// backend's vocabulary and drawn only where that backend has buffers to
    /// speak of. See [`Settings::buffers`].
    Audio,
    /// How soloing listens, and which outputs it is heard on.
    Solo,
    /// Whether livemix starts with the desktop session.
    Startup,
    /// Where livemix listens, which is the one setting that only takes effect
    /// when it is started again.
    Server,
    /// Where recordings are written.
    ///
    /// The one thing about tracks that is a setting rather than a mix, which is
    /// why it is here and not in the tracks window: what a lane holds is looked
    /// at there, and where the files land is the machine's business.
    Tracks,
    /// How the surface itself is arranged. Nothing to set, only the one thing
    /// to undo: an arrangement is made by moving windows, not by filling in a
    /// form, so the page for it is where you go to give that up.
    Layout,
    /// Which other livemix instances this one is joined to, the key one has to
    /// present to join this one, and how signal is carried between them.
    ///
    /// Beside the server page, because both are about how this machine is
    /// reached across a network rather than about what it does to a signal —
    /// and because the address a peer is given is the address the server page
    /// is about, read from the other side.
    ///
    /// Named for the network rather than for the peers on it: a link is what
    /// this page is mostly about, but the transport under one is here too, and
    /// somebody looking for which port signal arrives on was not looking for a
    /// list of machines.
    Network,
    /// Which MIDI devices this desk listens to, and as what.
    ///
    /// Beside the audio page rather than among the mixing ones: both are about
    /// which of the machine's hardware livemix has a claim on, and neither is
    /// about what happens to a signal once it is in.
    Midi,
}

impl SettingsTab {
    const ALL: [Self; 10] = [
        Self::Meters,
        // Beside the meters: both are about how a level is *read*, and the one
        // answer they share — the headroom — is on the page above.
        Self::Analyzer,
        Self::Solo,
        Self::Audio,
        // Beside the audio page for the reason tracks is, and ahead of it: both
        // name hardware the mixer has a claim on, where where a take is written
        // is a directory.
        Self::Midi,
        // Beside the audio page: both are about what livemix does with the
        // machine it is running on rather than with the mix.
        Self::Tracks,
        // Beside startup rather than beside the clock: both are about how this
        // server is reached and run rather than about what it does to audio,
        // and both are settings livemix does not own alone.
        Self::Server,
        // And beside it, for the reason it is: one is where this machine
        // listens and the other is what it dials, which are one subject read
        // from two ends.
        Self::Network,
        Self::Startup,
        Self::Layout,
    ];

    /// The message this page is named by. A key rather than the name itself:
    /// it is read off a tab in whatever language the surface is in.
    ///
    /// **Every page is named the same wherever it is read.** This used to take
    /// the running backend, so that the clock tab could rename itself between
    /// "Graph clock" and "Device buffer" — a tab that moves under the pointer as
    /// a daemon comes up. It is the *section* that is named in the backend's
    /// words now, which is where the vocabulary was always about something; see
    /// [`Settings::section_title`].
    fn label(self) -> &'static str {
        match self {
            Self::Meters => "meters-title",
            Self::Analyzer => "analyzer-title",
            Self::Solo => "solo-title",
            Self::Audio => "audio-title",
            Self::Startup => "startup-title",
            Self::Server => "server-title",
            Self::Network => "network-title",
            Self::Midi => "midi-title",
            Self::Tracks => "tracks-title",
            Self::Layout => "layout-title",
        }
    }

    /// What a browser test presses this tab by.
    ///
    /// The variant rather than the label: a label is read off the page in
    /// whatever language the surface is in, and a test that pressed a tab by
    /// its English name would be a test that only passes in English.
    fn test_name(self) -> &'static str {
        match self {
            Self::Meters => "meters",
            Self::Analyzer => "analyzer",
            Self::Solo => "solo",
            Self::Audio => "audio",
            Self::Startup => "startup",
            Self::Server => "server",
            Self::Network => "network",
            Self::Midi => "midi",
            Self::Tracks => "tracks",
            Self::Layout => "layout",
        }
    }

    /// The same icon the page's subject wears elsewhere, so a tab is
    /// recognizable from whatever led here.
    fn icon(self) -> &'static str {
        match self {
            Self::Meters => "adjustments-vertical",
            // The analyzer window's own picture, so a tab is recognizable from
            // the plot it is about.
            Self::Analyzer => "chart-bar",
            Self::Solo => "speaker-wave",
            // The stack livemix runs on, which is the machine rather than the
            // mix: the same picture the DSP panel's own subject wears. It leads
            // the page, and the buffers under it are what it decides, so the tab
            // wears the stack's picture rather than the clock's.
            Self::Audio => "cpu-chip",
            Self::Startup => "power",
            Self::Server => "globe-alt",
            // Two of something joined, which is what a link is. The server page
            // beside it wears the globe: one machine on a network, and this is
            // two of them.
            Self::Network => "link",
            // The glyph a MIDI strip wears on the desk, so the page and the
            // channels it is about are recognizable as one subject.
            Self::Midi => "musical-note",
            // The same picture the tracks window wears, so a tab is
            // recognizable from whatever led here.
            Self::Tracks => "film",
            Self::Layout => "rectangle-group",
        }
    }
}

/// How narrow the window has to get before the rail goes on top. A page here is
/// paragraphs of explanation, and what is left of one squeezed in beside a rail
/// cannot be read at all, which is worse than a row of tabs costing the page a
/// little of its height.
const NARROW_BELOW: f64 = 30.0 * 16.0;

pub(crate) enum Msg {
    /// Something this component reads moved.
    Changed,
    SetL10n(L10n),
    SetMixView(MixView),
    /// Read the desk in the dark, or in daylight.
    SetTheme(Theme),
    /// The window became too narrow to read a page beside the rail, or wide
    /// enough again.
    SetNarrow(bool),
    /// Show another page. Nothing moves here: it is the layout that decides,
    /// and it comes back as a prop.
    Pick(SettingsTab),
    /// Listen to one of the MIDI devices the graph is offering, by writing a
    /// rule that names it.
    ///
    /// The rule is [`midi_offers`]'s: what the device says about itself that
    /// survives a replug, which is a `node.name` where a node is a device and
    /// the `port.alias`es of one endpoint group where the node is a bridge
    /// carrying several. Carried whole rather than rebuilt here, because what
    /// tells those two apart is the shape of the graph the row was drawn from.
    AddMidiDevice(api::Rule),
    /// What livemix does with what one device sends.
    SetMidiRole(api::MidiDeviceId, api::MidiRole),
    /// Whether livemix tells one device where its controls are.
    SetMidiFeedback(api::MidiDeviceId, bool),
    /// Whether a machine on the far end of a link may listen to one device.
    SetMidiAdvertise(api::MidiDeviceId, bool),
    /// Whether this machine takes signal over UDP, and so whether a port is
    /// open at all.
    SetDatagrams(bool),
    /// Which address that socket is bound to, or every interface for an empty
    /// one.
    SetDatagramHost(String),
    /// Open or put away the menu that address is picked from. The same menu the
    /// Address page opens; see [`Msg::HostMenu`].
    DatagramHostMenu(bool),
    /// Which port it takes them on, while it is taking them.
    ///
    /// Separate from [`Self::SetDatagrams`] because the two are asked in
    /// different words: one is whether this door is open and the other is which
    /// door it is, and a person changing the number has already answered the
    /// first question.
    SetDatagramPort(u16),
    /// How many runs out of order an arriving stream will wait through.
    SetJitter(u32),
    /// Whether this desk listens to one device on another machine.
    Subscribe(api::MachineId, api::MidiDeviceId, bool),
    /// And whether it is asking to drive it as well as hear it.
    Drive(api::MachineId, api::MidiDeviceId, bool),
    /// One field of the peer being typed in.
    SetPeerDraft(PeerField, String),
    /// Write the peer being typed in, and clear the fields.
    AddPeer,
    /// Stop being joined to one.
    RemovePeer(api::PeerId),
    /// Put this machine's own key on the clipboard, which is what joining takes:
    /// it is pasted into the *other* machine.
    CopyPeerKey,
    /// Stop listening to one.
    RemoveMidiDevice(api::MidiDeviceId),
    /// Bring a retired device back. The counterpart to `RemoveMidiDevice`, which
    /// no longer deletes anything; see `Settings::retire_midi_device`.
    RestoreMidiDevice(api::MidiDeviceId),
    /// Change which strips the mixer shows, or how many of each at a time.
    /// Where a soloed strip is tapped.
    SetSolo(Insertion),
    /// Whether the cue is heard through a mute.
    SetSoloIgnoresMute(bool),
    /// Where the result of a solo is heard: on a monitor, or in the mix.
    SetSoloMode(SoloMode),
    /// How far the material that was not soloed drops, in whole decibels off
    /// the slider. See [`DIM_FLOOR_DB`].
    SetSoloDim(i32),
    /// Whether a new solo cancels the others.
    SetSoloExclusive(bool),
    /// Cue trim, in whole decibels off the slider.
    SetSoloLevel(i32),
    SetAttack(Attack),
    SetRelease(Release),
    SetPeak(PeakHold),
    /// Where a level stops reading as comfortable, which every meter, every peak
    /// readout and the analyzer's own colours are banded by.
    SetHeadroom(Headroom),
    /// Where a meter's scale bottoms out.
    SetSilence(Silence),
    /// How far down every analyzer reads by default.
    SetAnalyzerRange(AnalyzerRange),
    /// What an analyzer's levels are coloured on.
    SetAnalyzerScheme(AnalyzerScheme),
    /// Open or close the buffer size menu.
    ToggleSizes(bool),
    /// Want this quantum, or `None` to leave the graph to negotiate its own.
    SetQuantum(Option<u32>),
    /// Look at another device's own buffer size, by the name it is published
    /// under. The empty string is the row that stands for none of them.
    PickDevice(String),
    /// Open or close the selected device's buffer size menu.
    ToggleDeviceSizes(bool),
    /// Ask the selected device to run at this period, or `None` to take the ask
    /// back and leave it at whatever the desk is asking for.
    SetDevicePeriod(Option<u32>),
    /// Want this rate in Hz, or `None` to take whatever is settled on.
    SetRate(Option<u32>),
    SetEnforce(bool),
    /// Whether the audio thread asks to preempt the rest of the machine, or
    /// `None` to leave it to however the server was launched.
    ///
    /// The third state is what the reset lands on, and it is a real answer rather
    /// than an absence: whether realtime is available at all depends on how the
    /// machine is set up, so "as livemix was started" is a better default than
    /// anything a browser could have stored.
    SetRealtime(Option<bool>),
    /// Run on this audio backend, or `None` to go back to whatever livemix was
    /// launched with.
    ///
    /// **A backend that cannot run here is still a legal choice.** Whether one is
    /// available is a fact about the machine this minute — a daemon comes back, a
    /// build changes — so the page reports the mismatch rather than refusing the
    /// write, and the answer is still there when it becomes true.
    SetBackend(Option<api::AudioBackendKind>),
    /// Write the graph's forced size and rate now, as currently selected.
    ///
    /// **Carries nothing**, which is the rule every other press here follows: it
    /// says what was pressed, and `update` reads what that means out of the
    /// model. Apply used to carry the size, which made it the one control that
    /// could act on a stale one.
    Force,
    SetAutostart(bool),
    /// Listen on this host, keeping the port.
    SetHost(String),
    /// Open or put away the menu the address is picked from.
    ///
    /// Which row of it is lit, and whether the custom field is the one being
    /// typed into, is the menu's own business now — see
    /// [`crate::components::AddressMenu`]. This page only says whether it is up.
    HostMenu(bool),
    /// Listen on this port, or on one the machine picks with `None`.
    SetPort(Option<u16>),
    /// Give the stored address up, so that whatever the server was launched
    /// with stands again.
    ClearBind,
    /// Write recordings here. An empty string gives the choice up, leaving the
    /// data directory livemix picks for itself.
    SetTracksDirectory(String),
    SetZoomFocus(api::ZoomFocus),
    SetReturnOnStop(bool),
    /// Ask the server to restart onto what is stored, and follow it there.
    ApplyRestart,
    /// Whether this machine carries its inputs to another rather than mixing.
    SetSatellite(bool),
    /// Ask the server to show its log directory on its own machine.
    OpenLogs,
    /// Put the surface back the way it ships. Nothing happens here: the layout
    /// belongs to the window manager, and this only asks.
    ResetLayout,
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    /// The page on show, which is the layout's to decide.
    pub(crate) tab: SettingsTab,
    /// A device the window has been *aimed* at, by the name it is published
    /// under, or `None` for a window nobody pointed at one.
    ///
    /// **A starting point rather than a controlled value.** Which device the
    /// audio page is showing is this page's own business once it is up — the
    /// picker is a control like any other — so this is adopted when it changes
    /// and never written back. What it is for is the press beside a device's
    /// readings in the DSP window: that press names an endpoint, and a settings
    /// window that opened on the right page with nothing picked would be a press
    /// that got you halfway.
    #[prop_or_default]
    pub(crate) device: Option<Rc<str>>,
    /// The meter settings as they currently stand.
    pub(crate) meters: MeterConfig,
    /// How every analyzer is read, as stored.
    pub(crate) analyzer: AnalyzerConfig,
    /// What livemix wants of the clock, as stored.
    pub(crate) graph: GraphConfig,
    /// How soloing listens, as stored.
    pub(crate) solo: SoloConfig,
    /// Where livemix is asked to listen, as stored, which is not the same as
    /// where it *is* listening. What it is actually on comes from the server,
    /// through `Global::server`, and the difference between the two is the
    /// whole of what the page has to say.
    pub(crate) server: api::ServerConfig,
    /// Where recordings are written, as stored. What is *used* when nothing is
    /// stored comes from the server, through `Global::transport`, for the reason
    /// the bound address does: only the server can ask the platform.
    pub(crate) tracks: api::TracksConfig,
    /// Which desk this browser is reading, as stored. Passed through like the
    /// rest; what *draws* it is the stylesheet, and `crate::theme` is what puts
    /// it in force.
    pub(crate) theme: ThemeConfig,
    pub(crate) ontab: Callback<SettingsTab>,
    /// Ask for the whole arrangement of windows to be put back to what it ships
    /// as. Owned by the window manager, like the page on show is.
    pub(crate) onresetlayout: Callback<()>,
}

pub(crate) struct Settings {
    global: Global,
    _global_handle: ContextHandle<Global>,
    /// What this component watches. Held because dropping a
    /// listener is how you stop watching.
    _clock: Listener<()>,
    _autostart: Listener<()>,
    _server: Listener<()>,
    /// Where the links to other livemix instances stand, which is the one thing
    /// on the network page that moves without anybody touching it.
    _peers: Listener<()>,
    _shared_devices: Listener<()>,
    _ports: Listener<crate::state::Change<api::PortId>>,
    /// The patchbay, which is where every reading about a *device* lives: what
    /// it will take, and what livemix has it open at.
    ///
    /// **Not watched at all until now, and the page read them anyway.** A
    /// device's node is upserted when a stream is opened on it, so the readings
    /// under the device picker only moved when something *else* — the clock, a
    /// port, a setting — happened to wake this component. Which is why a size
    /// picked for a device went on being reported against the period the device
    /// was running before it, until a click elsewhere re-rendered the page and
    /// the reading caught up on its own.
    _graph: Listener<()>,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
    /// What the mixer is showing. Read from context rather than passed down,
    /// because it is owned above both this window and the mixer it describes:
    /// the two are looking at one thing from either side.
    view: MixView,
    _view_handle: ContextHandle<MixView>,
    /// One handle per thing that can be in flight, so that two settings changed
    /// in one gesture are never each other's cancelled request. Applying a
    /// quantum and storing one is the case that made this necessary, and the
    /// window only makes it easier to do two at once.
    /// Whether the buffer size menu is open, and the button it hangs off.
    sizes_open: bool,
    sizes_anchor: NodeRef,
    /// Which device the per-device row below the desk's size is about, by the
    /// name it is published under, and the same two for *its* menu.
    ///
    /// **One device at a time, which is what the picker is for.** A machine has
    /// as many endpoints as it has, and the form is one control per row — so the
    /// list of devices is a control and what it selects is the row under it,
    /// rather than the page growing a row per sound card.
    ///
    /// Empty is nothing chosen, which is where the page starts: a device's
    /// buffer size is a thing to go looking for, and offering one before it has
    /// been asked for would be the page naming an arbitrary endpoint.
    device: String,
    device_sizes_open: bool,
    device_sizes_anchor: NodeRef,
    /// The window itself, and whether it is too narrow to hold a page beside
    /// the rail of tabs. Measured rather than guessed from the viewport: the
    /// same window is wide in the centre dock and narrow at the side.
    root: NodeRef,
    width: SizeWatch,
    narrow: bool,
    /// Whether the menu the address is picked from is up.
    ///
    /// Only whether. Which row is lit, and whether the custom field is the one
    /// being typed into, belongs to the menu — it is asked in two places now,
    /// and a mode this page kept would be a mode the UDP setting could not have
    /// without a second copy of it. See [`crate::components::AddressMenu`].
    host_menu: bool,
    /// The button that menu opens against.
    host_anchor: NodeRef,
    /// The same two, for the address UDP is taken on. Separate rather than one
    /// pair of fields shared: both menus can be reached from one surface, and a
    /// single open flag would put the Address page's menu up against the UDP
    /// setting's button.
    datagram_host_menu: bool,
    datagram_host_anchor: NodeRef,
    /// The UDP port to go back to when it is switched on again.
    ///
    /// The stored config spells "off" as no port at all, so the number is gone
    /// the moment somebody turns this off. That is right for the config — a
    /// machine that is not taking datagrams has no port — and wrong for the
    /// person in front of the page, who set 9000, turned it off to try
    /// something, and would have to type it again. So the page keeps the last
    /// one for as long as it is open. It is deliberately not stored: a number
    /// nothing is listening on is not a setting.
    datagram_port: Option<u16>,
    /// What is being waited for, once a restart has been asked for.
    ///
    /// The page cannot be told when the server comes back, because the socket
    /// that would tell it is one of the things that goes. So this is what is
    /// drawn instead of the apply button, and `ui::follow` is what watches for
    /// the new address on its own.
    restarting: Option<Restarting>,
    /// The peer being typed in, before there is one.
    ///
    /// A draft rather than a row written as it is typed, which is the one place
    /// on these pages that needs one: every other setting is a control that
    /// commits on its own, and a peer is *three* fields that only mean anything
    /// together — an address with no key is a knock that will be refused, and
    /// writing one as soon as an address was typed would put a row in the list
    /// that could never connect and that somebody would have to go and delete.
    peer_draft: PeerDraft,
}

/// Which of the three fields under the peer list moved.
///
/// One message with a field rather than three messages, because they are one
/// draft: what they are for is the row that is written when all of it is there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PeerField {
    Address,
    Key,
    Name,
}

/// What is in the fields under the peer list, before Add is pressed.
#[derive(Default, PartialEq, Eq)]
struct PeerDraft {
    address: String,
    key: String,
    name: String,
}

impl PeerDraft {
    /// What would be stored, or `None` while it is not yet a peer.
    ///
    /// The address has to parse and the key has to be there. The *name* is
    /// optional for the reason it is optional on a device: the far end says what
    /// it calls itself, and a name here is only for when that is not what this
    /// desk calls it.
    fn peer(&self) -> Option<api::Peer> {
        let address = self.address.trim().parse().ok()?;
        let key = self.key.trim();

        if key.is_empty() {
            return None;
        }

        Some(api::Peer {
            address,
            key: key.to_owned(),
            name: Some(self.name.trim())
                .filter(|name| !name.is_empty())
                .map(str::to_owned),
        })
    }
}

impl Component for Settings {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = ctx
            .link()
            .context::<Global>(Callback::noop())
            .expect_throw("missing global");

        let _clock = global.on_clock(ctx.link().callback(|()| Msg::Changed));
        let _autostart = global.on_autostart(ctx.link().callback(|()| Msg::Changed));
        // The addresses this machine has, which move when a cable is plugged in
        // or a tunnel comes up, and where the server actually ended up.
        let _server = global.on_server(ctx.link().callback(|()| Msg::Changed));
        let _peers = global.on_peers(ctx.link().callback(|()| Msg::Changed));
        // What the joined machines are sharing, which moves when one of them is
        // edited or when a link comes up or goes.
        let _shared_devices = global.on_shared_devices(ctx.link().callback(|()| Msg::Changed));
        // The solo page lists which output ports are monitors, so it follows
        // the ports as well as the setting it edits.
        let _ports = global.on_ports(ctx.link().callback(|_| Msg::Changed));
        // The devices under the clock page: a backend that opens its own
        // publishes what each endpoint will take and what it was granted onto
        // that endpoint's node, and both move without anything else on this page
        // moving.
        let _graph = global.on_graph(ctx.link().callback(|()| Msg::Changed));

        let (l10n, _l10n_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetL10n))
            .expect_throw("missing l10n");

        let (view, _view_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetMixView))
            .expect_throw("missing mix view");

        Self {
            global,
            _global_handle,
            _clock,
            _autostart,
            _server,
            _peers,
            _shared_devices,
            _ports,
            _graph,
            l10n,
            _l10n_handle,
            view,
            _view_handle,
            sizes_open: false,
            sizes_anchor: NodeRef::default(),
            // Whatever the press that opened this window named, and nothing
            // where nobody named one: a device's readings are something to go
            // looking for, so the page starts on none of them unless it was
            // *sent* to one. See `Props::device`.
            device: ctx.props().device.as_deref().unwrap_or_default().to_owned(),
            device_sizes_open: false,
            device_sizes_anchor: NodeRef::default(),
            root: NodeRef::default(),
            width: SizeWatch::new(),
            narrow: false,
            host_menu: false,
            host_anchor: NodeRef::default(),
            datagram_host_menu: false,
            datagram_host_anchor: NodeRef::default(),
            datagram_port: None,
            restarting: None,
            peer_draft: PeerDraft::default(),
        }
    }

    /// **A press that named a device is adopted; a press that named none is
    /// not.** The aim outlives the press that made it (the window manager keeps
    /// it so the two cannot disagree), so it arrives again on every later
    /// render — and adopting it each time would drag the picker back to that
    /// endpoint every time anything else on the page moved. What is compared is
    /// therefore the *change*, exactly as the inspector compares its `reveal`.
    fn changed(&mut self, ctx: &Context<Self>, old: &Self::Properties) -> bool {
        if ctx.props().device != old.device
            && let Some(device) = ctx.props().device.as_deref()
        {
            self.device = device.to_owned();

            // A menu standing open over a row that is now about another device
            // would be a press landing somewhere nobody aimed it; the same rule
            // `Msg::PickDevice` keeps.
            self.device_sizes_open = false;
        }

        true
    }

    fn rendered(&mut self, ctx: &Context<Self>, _: bool) {
        self.width.observe(
            &self.root,
            NARROW_BELOW,
            ctx.link().callback(Msg::SetNarrow),
        );
    }

    fn destroy(&mut self, _: &Context<Self>) {
        self.width.disconnect();
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        let props = ctx.props();

        match msg {
            Msg::Changed => true,
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
            Msg::SetMixView(view) => {
                self.view = view;
                true
            }
            Msg::SetTheme(theme) => self.store_theme(ctx, ThemeConfig { theme }),
            Msg::SetNarrow(narrow) => {
                if self.narrow == narrow {
                    return false;
                }

                self.narrow = narrow;
                true
            }
            Msg::Pick(tab) => {
                props.ontab.emit(tab);
                false
            }
            Msg::SetSolo(insertion) => self.store_solo(
                ctx,
                SoloConfig {
                    insertion,
                    ..props.solo
                },
            ),
            Msg::SetSoloIgnoresMute(ignores_mute) => self.store_solo(
                ctx,
                SoloConfig {
                    ignores_mute,
                    ..props.solo
                },
            ),
            Msg::SetSoloMode(mode) => self.store_solo(ctx, SoloConfig { mode, ..props.solo }),
            Msg::SetSoloDim(db) => self.store_solo(
                ctx,
                SoloConfig {
                    dim_db: dim_from_knob(db),
                    ..props.solo
                },
            ),
            Msg::SetSoloExclusive(exclusive) => self.store_solo(
                ctx,
                SoloConfig {
                    exclusive,
                    ..props.solo
                },
            ),
            Msg::SetSoloLevel(db) => self.store_solo(
                ctx,
                SoloConfig {
                    level_db: (db as f32).clamp(SoloConfig::MIN_LEVEL_DB, SoloConfig::MAX_LEVEL_DB),
                    ..props.solo
                },
            ),
            Msg::SetAttack(attack) => self.store_meters(
                ctx,
                MeterConfig {
                    attack,
                    ..props.meters
                },
            ),
            Msg::SetRelease(release) => self.store_meters(
                ctx,
                MeterConfig {
                    release,
                    ..props.meters
                },
            ),
            Msg::SetPeak(peak) => self.store_meters(
                ctx,
                MeterConfig {
                    peak,
                    ..props.meters
                },
            ),
            Msg::SetHeadroom(headroom) => self.store_meters(
                ctx,
                MeterConfig {
                    headroom,
                    ..props.meters
                },
            ),
            Msg::SetSilence(silence) => self.store_meters(
                ctx,
                MeterConfig {
                    silence,
                    ..props.meters
                },
            ),
            Msg::SetAnalyzerRange(range) => self.store_analyzer(
                ctx,
                AnalyzerConfig {
                    range,
                    ..props.analyzer
                },
            ),
            Msg::SetAnalyzerScheme(scheme) => self.store_analyzer(
                ctx,
                AnalyzerConfig {
                    scheme,
                    ..props.analyzer
                },
            ),
            Msg::ToggleSizes(open) => {
                if self.sizes_open == open {
                    return false;
                }

                self.sizes_open = open;
                true
            }
            Msg::SetQuantum(quantum) => {
                // Picking closes the menu, including the picking of what was
                // already chosen, which is how a menu is dismissed by agreeing
                // with it.
                let redraw = mem::take(&mut self.sizes_open);
                self.store_graph(
                    ctx,
                    GraphConfig {
                        quantum,
                        ..props.graph
                    },
                );
                redraw
            }
            Msg::PickDevice(device) => {
                if self.device == device {
                    return false;
                }

                self.device = device;

                // A menu standing open over a row that is now about another
                // device would be a press landing somewhere nobody aimed it.
                self.device_sizes_open = false;
                true
            }
            Msg::ToggleDeviceSizes(open) => {
                if self.device_sizes_open == open {
                    return false;
                }

                self.device_sizes_open = open;
                true
            }
            Msg::SetDevicePeriod(period) => {
                // Picking closes the menu, exactly as the desk's own size does.
                let redraw = mem::take(&mut self.device_sizes_open);

                if self.device.is_empty() {
                    return redraw;
                }

                // Read, changed and written whole: one row holds every device's
                // answer, so the entry for all the others has to survive a write
                // about this one.
                let mut periods = self.device_periods();
                periods.set(&self.device, period);

                if let Some(payload) = periods.encode() {
                    self.global.set_config(
                        api::DevicePeriods::KEY,
                        payload,
                        api::DevicePeriods::SCOPE,
                    );
                }

                true
            }
            Msg::SetRate(rate) => self.store_graph(
                ctx,
                GraphConfig {
                    rate,
                    ..props.graph
                },
            ),
            Msg::SetEnforce(enforce) => self.store_graph(
                ctx,
                GraphConfig {
                    enforce,
                    ..props.graph
                },
            ),
            Msg::SetRealtime(realtime) => self.store_graph(
                ctx,
                GraphConfig {
                    realtime,
                    ..props.graph
                },
            ),
            Msg::SetBackend(backend) => self.store_graph(
                ctx,
                GraphConfig {
                    backend,
                    ..props.graph
                },
            ),
            // Read out of the props rather than carried on the message, which is
            // the rule a press already follows here: what is pressed is Apply,
            // and what Apply means is "the clock, as it is currently selected".
            Msg::Force => {
                let graph = props.graph;
                self.global.force_clock(graph.quantum, graph.rate);
                false
            }
            Msg::SetAutostart(enabled) => {
                if self.autostart().enabled == enabled {
                    return false;
                }

                self.global.set_autostart(enabled);
                false
            }
            Msg::SetHost(host) => {
                // The custom row's field commits whatever was typed, and an
                // emptied field is not an address to store: the setting stays
                // where it was, which the field already shows.
                if host.is_empty() {
                    return false;
                }

                self.store_bind(ctx, |bind| bind.host = host);
                true
            }
            Msg::HostMenu(open) => {
                if self.host_menu == open {
                    return false;
                }

                self.host_menu = open;
                true
            }
            Msg::SetPort(port) => {
                self.store_bind(ctx, |bind| bind.port = port.unwrap_or(api::Bind::RANDOM));
                false
            }
            Msg::SetTracksDirectory(directory) => {
                let directory = directory.trim();

                // Empty is not a path, it is the choice being given up: what
                // livemix picks for itself stands again, which is what the
                // placeholder in the field already says.
                let next = api::TracksConfig {
                    directory: (!directory.is_empty()).then(|| std::path::PathBuf::from(directory)),
                    ..ctx.props().tracks.clone()
                };

                self.store_tracks(ctx, next);
                true
            }
            Msg::AddMidiDevice(rule) => {
                let device = api::MidiDevice {
                    rule,
                    // Unnamed: the page draws what the device calls itself,
                    // which is what somebody just pressed. Storing a copy would
                    // be a second name to keep in step with the first.
                    name: None,
                    role: api::MidiRole::default(),
                    // Off until somebody says the hardware has something to
                    // move; see `api::MidiDevice::feedback`.
                    feedback: false,
                    // And off until somebody says other machines may listen to
                    // it. Naming a device here is telling *this* desk about it;
                    // handing it to whoever is on the network is a second thing
                    // to say, and it is said in the row rather than assumed.
                    advertise: false,
                    // Present: this is somebody adding a device, which is the
                    // opposite of retiring one.
                    gone: false,
                };

                if let Some(payload) = device.encode() {
                    self.global.set_config(
                        api::MidiDevice::key(api::MidiDeviceId::new(crate::ui::random_u64())),
                        payload,
                        api::MidiDevice::SCOPE,
                    );
                }

                true
            }
            Msg::SetMidiRole(id, role) => self.edit_midi_device(id, |device| {
                if device.role == role {
                    return false;
                }

                device.role = role;
                true
            }),
            // **Taking a device up is a row, and letting it go is its absence.**
            // The same shape a graph link has: what is stored is that this desk
            // wants it, and a device that stops being shared leaves the row
            // exactly where it was — for the reason a rule naming an unplugged
            // device stays a rule.
            Msg::Subscribe(machine, device, listening) => {
                let key = api::Subscription::key(machine, device);

                match listening {
                    true => {
                        let subscription = api::Subscription {
                            // Drawn here, and this desk's own: everything
                            // downstream names a device by it, and the sharing
                            // machine's number is not a name this one can use.
                            local: api::MidiDeviceId::new(crate::ui::random_u64()),
                            driving: false,
                        };

                        let Some(payload) = subscription.encode() else {
                            return false;
                        };

                        self.global
                            .set_config(key, payload, api::Subscription::SCOPE);
                    }
                    // Which takes the claim with it: driving something this desk
                    // is not listening to is not a state to be in.
                    false => self.global.remove_config(key, api::Subscription::SCOPE),
                }

                true
            }
            // Asking is not having: which machine drives a device is the sharing
            // end's answer, and this only says that this one would like to. What
            // is drawn is what came back.
            Msg::Drive(machine, device, driving) => self.edit_subscription(machine, device, |s| {
                if s.driving == driving {
                    return false;
                }

                s.driving = driving;
                true
            }),
            // Off is `None` and on is a port, so turning it on has to pick one.
            // **The same number every time rather than one the system chose**,
            // because a firewall rule written against a port that moves is a rule
            // that stops working at the next restart. Somebody who needs another
            // edits the row.
            Msg::SetJitter(depth) => self.edit_peer_config(|mine| {
                if mine.jitter == depth {
                    return false;
                }

                mine.jitter = depth;
                true
            }),
            Msg::SetDatagrams(on) => {
                // Switching it back on returns to whatever port was last set
                // rather than to the default, so that somebody who set a port,
                // turned this off and turned it on again does not have to set
                // the number a second time. The stored config says `None` while
                // it is off and so cannot hold it, which is why the page does.
                let fallback = self.datagram_port.unwrap_or(DATAGRAM_PORT);
                let mut previous = None;

                let changed = self.edit_peer_config(|mine| {
                    previous = mine.datagrams;

                    let wanted = on.then_some(fallback);

                    if mine.datagrams == wanted {
                        return false;
                    }

                    mine.datagrams = wanted;
                    true
                });

                if let Some(port) = previous {
                    self.datagram_port = Some(port);
                }

                changed
            }
            Msg::SetDatagramHost(host) => {
                // An emptied field is every interface rather than nothing: that
                // is the default this setting exists to move off, so giving the
                // address up has somewhere to land.
                let wanted = (!host.is_empty()).then_some(host);

                self.edit_peer_config(|mine| {
                    if mine.datagram_host == wanted {
                        return false;
                    }

                    mine.datagram_host = wanted;
                    true
                })
            }
            Msg::DatagramHostMenu(open) => {
                if self.datagram_host_menu == open {
                    return false;
                }

                self.datagram_host_menu = open;
                true
            }
            Msg::SetDatagramPort(port) => self.edit_peer_config(|mine| {
                // Only while it is on: the field is disabled when it is off, so
                // a message arriving then is not a person typing.
                if mine.datagrams.is_none() || mine.datagrams == Some(port) {
                    return false;
                }

                mine.datagrams = Some(port);
                true
            }),
            Msg::SetMidiAdvertise(id, advertise) => self.edit_midi_device(id, |device| {
                if device.advertise == advertise {
                    return false;
                }

                device.advertise = advertise;
                true
            }),
            Msg::SetMidiFeedback(id, feedback) => self.edit_midi_device(id, |device| {
                if device.feedback == feedback {
                    return false;
                }

                device.feedback = feedback;
                true
            }),
            Msg::SetPeerDraft(field, value) => {
                let draft = &mut self.peer_draft;

                match field {
                    PeerField::Address => draft.address = value,
                    PeerField::Key => draft.key = value,
                    PeerField::Name => draft.name = value,
                }

                true
            }
            // Cleared on the way out, so the fields are ready for the next one
            // rather than still holding the last: adding two peers is the case
            // where a form that kept its contents would have somebody editing a
            // key they had already used.
            Msg::AddPeer => {
                let Some(peer) = self.peer_draft.peer() else {
                    return false;
                };

                if let Some(payload) = peer.encode() {
                    self.global.set_config(
                        api::Peer::key_of(api::PeerId::new(crate::ui::random_u64())),
                        payload,
                        api::Peer::SCOPE,
                    );
                }

                self.peer_draft = PeerDraft::default();
                true
            }
            Msg::RemovePeer(id) => {
                self.global
                    .remove_config(api::Peer::key_of(id), api::Peer::SCOPE);
                true
            }
            Msg::CopyPeerKey => {
                let key = self
                    .global
                    .configs()
                    .borrow()
                    .get(&api::PeerConfig::KEY)
                    .and_then(api::PeerConfig::decode)
                    .and_then(|config| config.key);

                if let Some(key) = key {
                    crate::ui::copy(&key);
                }

                false
            }
            Msg::RemoveMidiDevice(id) => self.retire_midi_device(id, true),
            Msg::RestoreMidiDevice(id) => self.retire_midi_device(id, false),
            Msg::SetZoomFocus(zoom_focus) => {
                let next = api::TracksConfig {
                    zoom_focus,
                    ..ctx.props().tracks.clone()
                };

                self.store_tracks(ctx, next);
                true
            }
            Msg::SetReturnOnStop(return_on_stop) => {
                let next = api::TracksConfig {
                    return_on_stop,
                    ..ctx.props().tracks.clone()
                };

                self.store_tracks(ctx, next);
                true
            }
            Msg::SetSatellite(satellite) => {
                if ctx.props().server.satellite == satellite {
                    return false;
                }

                // The rest of the row untouched, for the reason clearing the
                // address leaves this one alone: they are two settings that
                // happen to share a row.
                self.store_server(
                    ctx,
                    api::ServerConfig {
                        satellite,
                        ..ctx.props().server.clone()
                    },
                );

                true
            }
            Msg::ClearBind => {
                self.host_menu = false;
                // The address alone: what this machine *is* is a different
                // setting in the same row, and clearing the address must not
                // turn a satellite back into a mixer.
                self.store_server(
                    ctx,
                    api::ServerConfig {
                        bind: None,
                        ..ctx.props().server.clone()
                    },
                );
                true
            }
            Msg::ApplyRestart => {
                // Started before the request rather than after it, because the
                // first attempt is deliberately delayed and the request is the
                // slower half: what must not happen is this page sitting on a
                // dead socket with nothing watching for the new address.
                self.restarting = Some(match self.restart_origin(ctx) {
                    Some(origin) => {
                        crate::ui::follow(origin.clone());
                        Restarting::Following(origin)
                    }
                    None => Restarting::Lost,
                });

                self.global.restart();
                true
            }
            Msg::OpenLogs => {
                self.global.open_logs();
                false
            }
            Msg::ResetLayout => {
                props.onresetlayout.emit(());
                false
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let current = ctx.props().tab;
        let link = ctx.link();

        let tabs = SettingsTab::ALL.into_iter().map(move |tab| {
            let active = tab == current;
            let onclick = link.callback(move |_: MouseEvent| Msg::Pick(tab));

            html! {
                <li>
                    <button
                        type="button"
                        class={classes!("tab", active.then_some("active"))}
                        aria-pressed={active.to_string()}
                        data-test={format!("settings-tab-{}", tab.test_name())}
                        {onclick}
                    >
                        <span class={classes!("icon", tab.icon())} aria-hidden="true" />
                        <span class="tab-text">{self.l10n.text(tab.label())}</span>
                    </button>
                </li>
            }
        });

        let page = match current {
            SettingsTab::Meters => self.meters_page(ctx),
            SettingsTab::Analyzer => self.analyzer_page(ctx),
            SettingsTab::Audio => self.audio_page(ctx),
            SettingsTab::Solo => self.solo_page(ctx),
            SettingsTab::Startup => self.startup_page(ctx),
            SettingsTab::Server => self.server_page(ctx),
            SettingsTab::Network => self.network_page(ctx),
            SettingsTab::Midi => self.midi_page(ctx),
            SettingsTab::Tracks => self.tracks_page(ctx),
            SettingsTab::Layout => self.layout_page(ctx),
        };

        html! {
            <div
                class={classes!("settings-window", self.narrow.then_some("settings-narrow"))}
                ref={self.root.clone()}
            >
                <ol class="settings-tabs">{ for tabs }</ol>
                <div class="settings-page">{page}</div>
            </div>
        }
    }
}

impl Settings {
    /// How every meter on the surface moves. One stored value, which every
    /// meter follows at once: that is the point of it being here rather than
    /// on each strip.
    fn meters_page(&self, ctx: &Context<Self>) -> Html {
        let config = ctx.props().meters;
        let link = ctx.link();
        let fresh = MeterConfig::default();

        html! {
            <div class="form">
                <span class="form-hint">{self.l10n.text("meters-global-hint")}</span>

                {self.chooser("meters-attack", "meters-attack-hint",
                    self.named(Attack::ALL, |value| value.label()),
                    config.attack,
                    link.callback(Msg::SetAttack),
                    link.callback(move |()| Msg::SetAttack(fresh.attack)))}

                {self.chooser("meters-release", "meters-release-hint",
                    self.named(Release::ALL, |value| value.label()),
                    config.release,
                    link.callback(Msg::SetRelease),
                    link.callback(move |()| Msg::SetRelease(fresh.release)))}

                {self.chooser("meters-peak", "meters-peak-hint",
                    self.named(PeakHold::ALL, |value| value.label()),
                    config.peak,
                    link.callback(Msg::SetPeak),
                    link.callback(move |()| Msg::SetPeak(fresh.peak)))}

                // The two answers here that are *values* rather than words, so
                // they are the ones whose rows read the value; see
                // `Headroom::label`.
                {self.chooser("meters-headroom", "meters-headroom-hint",
                    valued(Headroom::ALL, |value| value.label()),
                    config.headroom,
                    link.callback(Msg::SetHeadroom),
                    link.callback(move |()| Msg::SetHeadroom(fresh.headroom)))}

                {self.chooser("meters-silence", "meters-silence-hint",
                    valued(Silence::ALL, |value| value.label()),
                    config.silence,
                    link.callback(Msg::SetSilence),
                    link.callback(move |()| Msg::SetSilence(fresh.silence)))}
            </div>
        }
    }

    /// How every analyzer on the surface is read.
    ///
    /// A page of its own beside the meters rather than two more rows on that
    /// one: a meter is a ladder read by height and an analyzer is a field read
    /// by colour, so how far each reaches and what its colours mean are two
    /// questions about two pictures. The one they share stays where every meter
    /// reads it from — the headroom is on the page above, and both of the ramps
    /// here turn on it.
    fn analyzer_page(&self, ctx: &Context<Self>) -> Html {
        let config = ctx.props().analyzer;
        let link = ctx.link();

        // **The same component the analyzer itself draws**, so the page and the
        // panel cannot come to say one setting in two vocabularies. What differs
        // between the two is only where the ballistics come from: this page has
        // no plot of its own, so it edits the defaults a fresh analyzer opens
        // at, where the panel edits the window it is in.
        html! {
            <div class="form">
                <Note
                    text={self.l10n.text("analyzer-global-hint")}
                    detail={self.l10n.text("analyzer-global-hint-detail")}
                />

                <AnalyzerSettings
                    analyzer={config}
                    onrange={link.callback(Msg::SetAnalyzerRange)}
                    onscheme={link.callback(Msg::SetAnalyzerScheme)}
                    attack={ctx.props().meters.attack}
                    release={ctx.props().meters.release}
                    onattack={link.callback(Msg::SetAttack)}
                    onrelease={link.callback(Msg::SetRelease)}
                />
            </div>
        }
    }

    /// How the running backend arrives at its block size.
    ///
    /// **What the running backend can do**, which is a different question from
    /// what this machine can do. Whether the daemon's settings object is bound is
    /// the machine's answer and moves under a running mixer; how the size is
    /// arrived at *at all* is the backend's, and is true before livemix starts.
    ///
    /// Nothing running reads as the graph's answer — that is what livemix ships
    /// expecting, and it is what every reading in the buffer section is named
    /// after. Greying the controls out because the answer is not known yet would
    /// be answering it: a setting is being stored for whatever runs next.
    ///
    /// Takes the clock rather than reading it, because its one caller is already
    /// holding the borrow — the section is drawn from that same read.
    fn quantum_control(clock: &api::GraphClockEvent) -> api::QuantumControl {
        clock
            .backend
            .map_or(api::QuantumControl::Negotiated, |kind| {
                kind.capabilities().quantum
            })
    }

    /// One word from the running backend's vocabulary.
    ///
    /// **The graph's names are the keys as they stand**, because that is what
    /// livemix ships expecting and what the rest of this file already spells; a
    /// backend that opens its own devices asks for the same key with `-device` on
    /// the end. Resolved here rather than at each reading so that the two
    /// vocabularies cannot come apart one string at a time — a key added to one
    /// and forgotten in the other is a page that says "quantum" in the middle of
    /// a column of periods.
    fn word(&self, key: &str, shared: bool) -> AttrValue {
        match shared {
            true => self.l10n.text(key),
            false => self.l10n.text(&format!("{key}-device")),
        }
    }

    /// The name the buffer section goes by, which is the running backend's word
    /// for what a size *is*.
    ///
    /// A quantum is PipeWire's word for one number the whole graph negotiates; a
    /// backend that opens its own devices has a period per device and no graph
    /// for anything to be a limit on; and one with no device at all has a clock
    /// and nothing whose buffer could be set. Three different things, so three
    /// names — and the tab above stays "Audio" in all three, because a tab that
    /// renames itself as a daemon comes up is one that moves under the pointer.
    fn section_title(control: api::QuantumControl) -> &'static str {
        match control {
            api::QuantumControl::Negotiated => "clock-title",
            api::QuantumControl::PerStream => "clock-title-device",
            api::QuantumControl::Fixed => "clock-title-fixed",
        }
    }

    /// Which stack livemix runs on, and what that stack's buffers are doing.
    ///
    /// **One page, because the second question is only answerable once the first
    /// is.** What a buffer size *is* — one number the whole machine shares, or a
    /// period livemix asks each device it opens for — is the backend's answer and
    /// not livemix's, and it is what decides which controls below are live and
    /// which of two vocabularies the readings are named in.
    ///
    /// **Every backend livemix knows is listed, including the ones this build has
    /// no code for.** Hiding those would make the list mean something different
    /// on every machine, and would turn "not built with it" into a row that is
    /// simply missing — which reads as livemix having forgotten, not as an
    /// answer. What they cannot do is *run*, and that is said underneath.
    fn audio_page(&self, ctx: &Context<Self>) -> Html {
        let clock = self.global.clock().borrow();
        let link = ctx.link();

        // Nothing has said yet which backends there are, which is a not-yet
        // rather than a machine with none: the burst that carries them is the
        // same one that carries the clock.
        if clock.backends.is_empty() {
            return html! {
                <div class="form">
                    <Note
                        text={self.l10n.text("backend-unknown")}
                        detail={self.l10n.text("backend-unknown-detail")}
                    />
                </div>
            };
        }

        let wanted = clock.backend_wanted;

        let choices = clock
            .backends
            .iter()
            .map(|status| {
                let kind = status.kind;

                self.choice(
                    self.l10n.text(&format!("clock-backend-{}", kind.name())),
                    wanted == Some(kind),
                    link.callback(move |()| Msg::SetBackend(Some(kind))),
                )
            })
            .collect::<Html>();

        // Said only when it is the answer. Wanted and running agreeing is the
        // ordinary case and needs no explanation; the two disagreeing is the
        // whole reason the stored value is never rewritten, so it is what the
        // page has to account for.
        let mismatch = wanted
            .filter(|&kind| clock.backend != Some(kind))
            .map(|kind| {
                let availability = clock
                    .backends
                    .iter()
                    .find(|status| status.kind == kind)
                    .map(|status| &status.availability);

                // Absent and merely-not-running read differently on purpose: one
                // is worth waiting for and the other is not.
                let key = match availability {
                    Some(api::Availability::Absent) => "clock-backend-absent",
                    _ => "clock-backend-unavailable",
                };

                let args = crate::l10n::args([("backend", kind.title())]);

                html! {
                    <Note
                        text={self.l10n.msg(key, &args)}
                        detail={self.l10n.msg(&format!("{key}-detail"), &args)}
                    />
                }
            });

        html! {
            <div class="form">
                <Note
                    text={self.l10n.text("backend-hint")}
                    detail={self.l10n.text("backend-hint-detail")}
                />

                {self.setting(
                    "clock-backend",
                    "clock-backend-hint",
                    html! { <div class="segmented-table">{choices}</div> },
                    Some(link.callback(|()| Msg::SetBackend(GraphConfig::default().backend))),
                )}

                {self.reading("clock-backend-state", match clock.backend {
                    Some(kind) => self.l10n.text(&format!("clock-backend-{}", kind.name())),
                    None => self.l10n.text("clock-backend-none"),
                })}

                {mismatch}

                {self.buffers(ctx, &clock)}

                // **livemix's own thread rather than the stack's, and last on the
                // page for that reason.** Everything above is about what the
                // machine will do; this is about what livemix asks of it, and it
                // is asked whichever backend is running — including the one with
                // no device at all, whose audio thread is still a thread and still
                // runs.
                {self.realtime_setting(ctx, &clock)}
            </div>
        }
    }

    /// What the running backend's buffers are doing, and what livemix asks of
    /// them.
    ///
    /// The two halves are ruled apart because the difference matters: a wanted
    /// size that has not been applied must never read as the one in force.
    fn buffers(&self, ctx: &Context<Self>, clock: &api::GraphClockEvent) -> Html {
        let config = ctx.props().graph;
        let link = ctx.link();

        let control = Self::quantum_control(clock);
        let shared_graph = control.is_shared();

        let heading = html! {
            <>
                <div class="form-rule" />
                <span class="form-heading">
                    {self.l10n.text(Self::section_title(control))}
                </span>
            </>
        };

        // **A backend with no device to ask has no section here, only an
        // explanation.** Every reading below is something a clock reported and
        // every control asks something of one; drawn against the null backend
        // they would each say "not known yet" for ever, which reads as livemix
        // having failed rather than as there being nothing to know.
        if !control.is_settable() {
            return html! {
                <>
                    {heading}
                    <Note
                        text={self.l10n.text("clock-fixed-hint")}
                        detail={self.l10n.text("clock-fixed-hint-detail")}
                    />
                </>
            };
        }

        // **What the desk is running, which is the desk's under either backend.**
        // The cycle every strip is mixed in, the rate it is mixed at, and the
        // format its ports negotiated — all three read off what the last cycle
        // actually saw, rather than off any one device.
        //
        // The rows under them are a graph's and only a graph's. A forced quantum,
        // a default and a limit are answers a daemon gives about a size the whole
        // machine shares; a backend that opens its own devices has each of them
        // *per endpoint*, with a different range, a different unit and a different
        // default on every one. So they are read on the device below, off that
        // device's own row. Printed here they were one endpoint's numbers —
        // whichever the cycle happened to be paced by, chosen without anybody
        // being asked — standing in for every device's.
        let readings = html! {
            <>
                {self.named_reading(self.word("clock-quantum", shared_graph),
                    frames(&self.l10n, clock.quantum, clock.rate))}
                {self.reading("clock-rate", hz(&self.l10n, clock.rate))}
                {self.reading("clock-format", clock.format.clone().map_or_else(
                    || self.l10n.text("clock-unknown"),
                    AttrValue::from,
                ))}

                if shared_graph {
                    <>
                        {self.reading("clock-forced", match clock.forced_quantum {
                            Some(quantum) => frames(&self.l10n, Some(quantum), clock.rate),
                            None => self.l10n.text("clock-not-forced"),
                        })}
                        {self.reading("clock-forced-rate", match clock.forced_rate {
                            Some(rate) => hz(&self.l10n, Some(rate)),
                            None => self.l10n.text("clock-not-forced"),
                        })}
                        {self.reading("clock-default-quantum",
                            frames(&self.l10n, clock.default_quantum, clock.rate))}
                        {self.reading("clock-default-rate", hz(&self.l10n, clock.default_rate))}
                        {self.reading("clock-limits", limits(&self.l10n, clock))}
                    </>
                }

                // What the clock reports, closed off from what livemix asks of
                // it below: a wanted size that has not been applied must not
                // read as the one in force.
                <div class="form-rule" />
            </>
        };

        let sizes_open = self.sizes_open;

        let sizes = sizes_open.then(|| {
            html! {
                <BufferSizes
                    anchor={self.sizes_anchor.clone()}
                    quantum={config.quantum}
                    rate={clock.rate}
                    // **No periods, because the desk's size is nobody's
                    // device's.** On a graph any number inside the window is one
                    // the daemon takes; under a backend that opens its own
                    // devices the cycle is livemix's block size, held to
                    // livemix's own bounds and to no endpoint's unit — each
                    // device separately fits it. A *device's* list is narrowed to
                    // what that device takes, and is opened from its own row
                    // below.
                    on_pick={link.callback(Msg::SetQuantum)}
                    on_close={link.callback(|()| Msg::ToggleSizes(false))}
                />
            }
        });

        let size_label = match config.quantum {
            Some(quantum) => AttrValue::from(
                self.l10n
                    .msg("clock-frames", &args([("frames", quantum.to_string())])),
            ),
            None => self.l10n.text("clock-auto"),
        };

        let wanted = config.quantum;

        // **Every dead control says why it is dead, next to itself.** These were
        // one paragraph under the Apply button that also silently accounted for
        // the switch above it, so the switch read as broken rather than as
        // answered. Held apart because they are genuinely different answers: one
        // is "not yet" and the other is "not here", and only the first is worth
        // waiting on.
        let backend = clock
            .backend
            .map(|kind| kind.title())
            .unwrap_or_default()
            .to_owned();

        // The line, and the paragraph behind the mark. The detail key is the
        // line's own with `-detail` on the end, which is what every split note
        // in this window is named by; see `components::Note`.
        let why = |key: &str| {
            let args = args([("backend", backend.clone())]);

            html! {
                <Note
                    text={self.l10n.msg(key, &args)}
                    detail={self.l10n.msg(&format!("{key}-detail"), &args)}
                />
            }
        };

        // One rule, said once and checked without a browser. See `remedies`.
        let (can_enforce, can_apply) =
            remedies(control, clock.writable, clock.forced_quantum == wanted);

        let enforce_why = (!can_enforce).then(|| why("clock-enforce-unavailable"));

        let apply_why = match (shared_graph, clock.writable) {
            (false, _) => Some(why("clock-apply-unavailable")),
            // The daemon's settings object is not bound, which is the machine's
            // answer rather than the backend's and may come back on its own.
            (true, false) => Some(html! {
                <Note
                    text={self.l10n.text("clock-unavailable")}
                    detail={self.l10n.text("clock-unavailable-detail")}
                />
            }),
            (true, true) => None,
        };

        html! {
            <>
                {heading}

                // **Which backend is running, and what that makes this section.**
                // What the size *is* depends on it and the two answers have
                // nothing in common: one warns that a force outlives livemix, the
                // other that only livemix is affected at all.
                {{
                    let (key, args) = match clock.backend {
                        // Nothing running yet. Said plainly rather than dressed
                        // as the graph's answer, which is what the section is
                        // *drawn* as while it waits.
                        // The pending line names no backend, since naming one is
                        // the whole of what it is waiting for.
                        None => ("clock-backend-pending-hint", args([("backend", "")])),
                        Some(kind) => (
                            if shared_graph { "clock-global-hint" } else { "clock-own-hint" },
                            args([("backend", kind.title())]),
                        ),
                    };

                    html! {
                        <Note
                            test="clock-said"
                            text={self.l10n.msg(key, &args)}
                            detail={self.l10n.msg(&format!("{key}-detail"), &args)}
                        />
                    }
                }}

                {readings}

                // Hand-rolled rather than going through `setting`, because the
                // hint here is computed from the wanted quantum rather than
                // being one fixed string. The reset is the same gesture all the
                // same: back to no opinion, which is what livemix ships asking
                // of the graph.
                <div
                    class="form-field"
                    title={self.l10n.text("settings-reset-hint")}
                    ondblclick={link.callback(|event: MouseEvent| {
                        event.prevent_default();
                        Msg::SetQuantum(GraphConfig::default().quantum)
                    })}
                >
                    <label class="form-label">
                        {self.l10n.text("clock-wanted")}
                        <Help text={self.wanted_hint(wanted, clock.rate, shared_graph)} />
                    </label>
                    <button
                        ref={self.sizes_anchor.clone()}
                        type="button"
                        class="btn value-select fill"
                        aria-haspopup="menu"
                        aria-expanded={sizes_open.to_string()}
                        data-test="clock-size"
                        onclick={link.callback(move |_: MouseEvent| Msg::ToggleSizes(!sizes_open))}
                    >
                        <span class="fill">{size_label}</span>
                        <span class="icon chevron-down" />
                    </button>
                    {sizes}
                </div>

                // **Only where the size is one thing the machine agrees on.**
                // Whether a size is reachable, and whether it was rounded on the
                // way in, are a *device's* answers under a backend that opens its
                // own devices — a different answer per endpoint — so they are
                // said beside the device they are about rather than beside a desk
                // cycle that no device decides. See `device_out_of_range` and
                // `device_running`.
                if shared_graph {
                    {self.out_of_range(wanted, clock)}
                }

                // **Beside the size, because they are one question asked twice.**
                // Neither says anything about latency alone — a size is a number
                // of frames and only a rate turns it into a time — which is why
                // the readings above already print them together.
                {self.rate_setting(ctx, config.rate)}
                {self.rate_refused(config.rate, clock, shared_graph)}

                // **Nothing to hold it against where the size is livemix`s alone.**
                // Enforcing is a remedy for a graph that other clients can move,
                // so on a backend that opens its own devices there is neither the
                // problem nor anything for the switch to do.
                {self.setting(
                    "clock-enforce",
                    "clock-enforce-hint",
                    html! {
                        <Switch
                            on={config.enforce}
                            onchange={link.callback(Msg::SetEnforce)}
                            test="clock-enforce"
                            disabled={!can_enforce}
                        />
                    },
                    Some(link.callback(|()| Msg::SetEnforce(GraphConfig::default().enforce))),
                )}

                {enforce_why}

                <div class="form-field">
                    // One action, whose meaning is always "make the graph match
                    // what is selected", including handing it back when what is
                    // selected is `Auto`. A separate release would be the same
                    // button for `Auto`, and with enforcement on it would lose a
                    // fight with the setting that put the force there. Nothing
                    // to write when the graph is already where it is wanted.
                    <button
                        type="button"
                        class="btn"
                        disabled={!can_apply}
                        title={self.l10n.text("clock-apply-hint")}
                        onclick={link.callback(|_: MouseEvent| Msg::Force)}
                    >
                        {self.l10n.text("clock-apply")}
                    </button>

                    {apply_why}
                </div>

                // **The devices, under everything that is the desk's.** Only on a
                // backend that opens its own: a graph has one quantum and every
                // device on the machine runs to it, so there is no second answer
                // to give and nothing to pick between.
                if !shared_graph {
                    {self.device_setting(ctx, clock)}
                }
            </>
        }
    }

    /// Whether livemix's own audio thread asks to preempt the rest of the
    /// machine.
    ///
    /// **Livemix's own thread rather than the clock's, and ruled off from it for
    /// that reason**: the block size is the machine's or the device's, this is
    /// ours. Drawn by every clock page including the one that has nothing else on
    /// it, which is why it is a method rather than a block inside one.
    ///
    /// The switch is drawn from what the server says it is asking for rather than
    /// from the stored setting, because the stored setting has a third state
    /// meaning "however livemix was launched" and only the server knows what that
    /// was. Exactly how autostart is drawn, and for the same reason. A platform
    /// with no mechanism gets no switch at all.
    fn realtime_setting(&self, ctx: &Context<Self>, clock: &api::GraphClockEvent) -> Html {
        if !clock.realtime_supported {
            return Html::default();
        }

        let link = ctx.link();
        let asking = clock.realtime_wanted;

        html! {
            <>
                <div class="form-rule" />

                {self.setting(
                    "clock-realtime",
                    "clock-realtime-hint",
                    self.switch(
                        "clock-realtime",
                        asking,
                        link.callback(|on| Msg::SetRealtime(Some(on))),
                    ),
                    Some(link.callback(|()| Msg::SetRealtime(GraphConfig::default().realtime))),
                )}

                // What was actually granted, which is not what was asked for on a
                // machine with no realtime to give. Below the switch rather than
                // up among the clock's readings: it is the answer to the control
                // directly above it.
                {self.reading("clock-realtime-state", self.l10n.text(match clock.realtime {
                    api::Realtime::Normal => "clock-realtime-normal",
                    api::Realtime::Direct => "clock-realtime-direct",
                    api::Realtime::Rtkit => "clock-realtime-rtkit",
                    api::Realtime::ProAudio => "clock-realtime-pro-audio",
                    api::Realtime::Denied => "clock-realtime-denied",
                }))}

                // Said only when it is the answer, and it is the one state here
                // nobody can do anything about from inside livemix.
                {(clock.realtime == api::Realtime::Denied).then(|| html! {
                    <Note
                        text={self.l10n.text("clock-realtime-denied")}
                        detail={self.l10n.text("clock-realtime-denied-detail")}
                    />
                })}
            </>
        }
    }

    /// Whether livemix starts with the desktop session.
    fn startup_page(&self, ctx: &Context<Self>) -> Html {
        let autostart = self.autostart();
        let link = ctx.link();

        // A platform livemix cannot install itself into gets an explanation
        // instead of a switch. Showing a dead control would only invite the
        // question this answers.
        if !autostart.supported {
            return html! {
                <div class="banner">
                    {self.l10n.text("startup-unsupported")}
                    <Help text={self.l10n.text("startup-unsupported-detail")} />
                </div>
            };
        }

        html! {
            <div class="form">
                <Note
                    text={self.l10n.text("startup-hint")}
                    detail={self.l10n.text("startup-hint-detail")}
                />

                {self.field(
                    "startup-enabled",
                    "startup-enabled-hint",
                    self.switch(
                        "startup-enabled",
                        autostart.enabled,
                        link.callback(Msg::SetAutostart),
                    ),
                )}
            </div>
        }
    }

    /// Where livemix listens, which is the one setting it cannot apply to
    /// itself while it runs.
    ///
    /// So the page stores and does not apply, and says so. That is the shape the
    /// clock page already has (storing a buffer size is not writing one to the
    /// graph), for a much stronger version of the same reason: the address is
    /// the one this browser is connected *through*, so applying it as it was
    /// typed would take the page away mid-word, and half a typed address is an
    /// address nothing is reachable at.
    ///
    /// The apply button is therefore separate, it only appears once what is
    /// stored differs from what is running, and it says where it will leave you
    /// before it is pressed.
    /// The peers this machine is joined to, and the key one has to present to
    /// join it.
    ///
    /// **Both halves on one page**, because joining two mixers is one gesture
    /// read from two screens: somebody copies this machine's key, walks to the
    /// other one, and pastes it beside this machine's address. A page that
    /// showed only the peers would be a page that never explains where the key
    /// somebody is being asked for comes from.
    fn network_page(&self, ctx: &Context<Self>) -> Html {
        let link = ctx.link();
        let peers = self.peers();

        // What this machine answers with. Absent only in the moment between a
        // fresh database and the write that seeds one, which nobody will see:
        // the server makes a key at startup because it is what somebody goes
        // looking for. See `livemix::shared::peer`.
        let mine = self
            .global
            .configs()
            .borrow()
            .get(&api::PeerConfig::KEY)
            .and_then(api::PeerConfig::decode)
            .unwrap_or_default();

        let key = mine.key.clone().unwrap_or_default();

        let own_key = self.field(
            "peers-own-key",
            "peers-own-key-hint",
            html! {
                <div class="form-reading-row">
                    // Monospace and shown in full, for the reason a path is:
                    // this is read off one screen and typed into another, and a
                    // credential elided in the middle is one nobody can check
                    // they copied.
                    <span class="form-reading" data-test="peers-own-key">{key.clone()}</span>
                    <button
                        type="button"
                        class="btn"
                        data-test="peers-copy-key"
                        disabled={key.is_empty()}
                        onclick={link.callback(move |_: MouseEvent| Msg::CopyPeerKey)}
                    >
                        <span class="icon clipboard" aria-hidden="true" />
                        <span>{self.l10n.text("peers-copy-key")}</span>
                    </button>
                </div>
            },
        );

        // **The fast path is switched on where datagrams are *received*.** That
        // is the end which has to bind a socket and open a firewall, so it is
        // the end that decides; a peer cannot ask for it remotely. A port rather
        // than a switch, because a firewall rule wants a number.
        let udp_on = mine.datagrams.is_some();

        // **Asked for and not bound**, which is the one way this setting can now
        // fail where it could not before. The socket is opened when the setting
        // is, so an address this machine does not have stops datagrams instead
        // of waiting for a restart, and the page would otherwise look exactly
        // like a machine that is working.
        //
        // Said only when the server reports *nothing* bound, rather than
        // whenever the two numbers differ. They differ for the moment a move
        // takes — the port is published as it is bound and this event is polled
        // on a clock — and a banner that appeared for one tick of every
        // successful move would be a warning nobody could read and everybody
        // would learn to ignore.
        let unbound = udp_on && self.global.server().borrow().datagrams.is_none();

        let datagrams = {
            let toggle = link.callback(move |_: MouseEvent| Msg::SetDatagrams(!udp_on));

            self.field(
                "peers-udp",
                "peers-udp-hint",
                html! {
                    <div class="form-reading-row">
                        <button
                            type="button"
                            class="btn"
                            data-test="peers-udp"
                            aria-pressed={udp_on.to_string()}
                            onclick={toggle}
                        >
                            {self.l10n.text("peers-udp")}
                        </button>
                    </div>
                },
            )
        };

        // The port is a field rather than a reading now: it is what somebody
        // opens in a firewall, and a machine that already has 8141 spoken for
        // needs to be able to say so rather than to give this up entirely.
        //
        // Shown while it is off as well, greyed rather than gone. A setting that
        // vanishes is a setting nobody can find again to turn back on, and the
        // number it would hold is the one thing a person wants to see before
        // they decide whether to.
        let datagram_port = {
            // Whatever is set, or the port that would be taken if this were
            // switched on — which is what the disabled field is showing, and is
            // the same number the switch itself would use.
            let showing = mine
                .datagrams
                .or(self.datagram_port)
                .unwrap_or(DATAGRAM_PORT);

            let onport = link.callback(move |e: Event| {
                let input: HtmlInputElement = e.target_unchecked_into();
                // Something that is not a port leaves it where it was, for the
                // reason the server page's own port field does it: there is
                // nowhere here to say no, and the field not having changed says
                // it well enough.
                let port = input.value().trim().parse::<u16>().unwrap_or(showing);
                Msg::SetDatagramPort(port)
            });

            self.field(
                "peers-udp-port",
                "peers-udp-port-hint",
                html! {
                    <input
                        class="input-text input-short"
                        type="number"
                        min="1"
                        max="65535"
                        data-test="peers-udp-port"
                        disabled={!udp_on}
                        value={showing.to_string()}
                        onchange={onport}
                    />
                },
            )
        };

        // Beside the port, and picked from the menu the Address page picks from:
        // "which address does this machine listen on" is one question, and a
        // person who has answered it once on this surface should not meet a
        // second control shaped differently for the second socket.
        let datagram_host = {
            // Every interface unless somebody pinned one, which is what the
            // stored `None` means and what the menu draws as picked.
            let host = mine
                .datagram_host
                .clone()
                .unwrap_or_else(|| api::Bind::ANY.to_owned());

            let menu = self.datagram_host_menu.then(|| {
                html! {
                    <AddressMenu
                        host={host.clone()}
                        addresses={self.global.server().borrow().addresses.clone()}
                        prompt={self.l10n.text("peers-udp-host")}
                        anchor={self.datagram_host_anchor.clone()}
                        test="peers-udp-host"
                        on_pick={link.callback(Msg::SetDatagramHost)}
                        on_close={link.callback(|()| Msg::DatagramHostMenu(false))}
                    />
                }
            });

            self.field(
                "peers-udp-host",
                "peers-udp-host-hint",
                html! {
                    <>
                        <button
                            ref={self.datagram_host_anchor.clone()}
                            type="button"
                            class="btn"
                            data-test="peers-udp-host"
                            disabled={!udp_on}
                            onclick={link.callback(|_: MouseEvent| Msg::DatagramHostMenu(true))}
                        >
                            <span class="icon globe-alt" aria-hidden="true" />
                            <span class="form-reading">{host}</span>
                        </button>
                        {menu}
                    </>
                },
            )
        };

        // Beside the port, because it is only worth setting where datagrams
        // are: nothing arrives out of order on the control socket, so a buffer
        // there would hold nothing and cost the holding.
        //
        // Disabled where they are not, rather than taken off the page. It used
        // to be hidden, which made turning UDP on grow a row underneath it —
        // a page that rearranges itself as you use it, and a setting nobody
        // knew was coming. Greyed, it says what it is and that it is waiting on
        // the switch above.
        let jitter = {
            let depth = mine.jitter;

            self.field(
                "peers-jitter",
                "peers-jitter-hint",
                html! {
                    <div class="form-reading-row">
                        {for JITTER_DEPTHS.iter().map(|&which| {
                            let set = link.callback(move |_: MouseEvent| Msg::SetJitter(which));

                            html! {
                                <button
                                    type="button"
                                    class="btn"
                                    data-test={format!("peers-jitter-{which}")}
                                    aria-pressed={(depth == which).to_string()}
                                    disabled={!udp_on}
                                    onclick={set}
                                >
                                    {match which {
                                        0 => self.l10n.text("peers-jitter-none"),
                                        which => AttrValue::from(which.to_string()),
                                    }}
                                </button>
                            }
                        })}
                    </div>
                },
            )
        };

        let states = self.global.peers().borrow();

        let rows = peers.into_iter().map(|(id, peer)| {
            let remove = link.callback(move |_: MouseEvent| Msg::RemovePeer(id));

            // Where it stands, which is the server's answer and not this page's
            // guess. A peer the server has not reported on yet reads as
            // `Connecting`, which is where a link starts.
            let link_state = states.iter().find(|link| link.id == id);
            let state = link_state.map(|link| link.state).unwrap_or_default();

            // Whether it is carrying over datagrams, which is a different
            // question from where it stands: a link that gave up on that is
            // carrying perfectly well over the socket this page arrived on.
            let fast = link_state.is_some_and(|link| link.fast);

            // What it has failed to carry, which is the one fault on this page
            // that a person would otherwise never see: a link losing signal
            // goes on working, and what arrives is a note that never sounded.
            let faults = link_state.map(|link| link.faults).unwrap_or_default();

            let address = peer.address.to_string();

            // The address is what tells one row from another until somebody
            // names it, so an unnamed peer is *headed* by its address rather
            // than drawn with the same string twice — which is what a name and
            // a reading that were both the address looked like.
            let (name, reading) = match &peer.name {
                Some(name) => (name.clone(), Some(address)),
                None => (address, None),
            };

            html! {
                <div class="form-field" data-test="peer">
                    <span class="form-label">{name}</span>

                    <span class="form-value form-reading-row">
                        // One word for where the link stands, drawn the same
                        // wherever a peer is named. The state rides the
                        // attribute rather than the class alone, so a browser
                        // test asks the question a person asks and not the one
                        // the stylesheet answers.
                        <span
                            class={classes!("peer-state", state.short())}
                            data-test="peer-state"
                            data-state={state.short()}
                        >
                            {self.l10n.text(peer_state_key(state))}
                        </span>

                        // Only when it is on, because the ordinary path is the
                        // one every link uses and a badge on all of them would
                        // say nothing.
                        if fast {
                            <span
                                class="peer-state"
                                data-test="peer-fast"
                                title={self.l10n.text("peers-fast-hint")}
                            >
                                {self.l10n.text("peers-fast")}
                            </span>
                        }

                        // Only where there is something to say, for the reason
                        // the fast badge is: every link carries a count, and a
                        // zero on all of them would be a number nobody reads.
                        if faults.any() {
                            <span
                                class={classes!("peer-state", "faulted")}
                                data-test="peer-faults"
                                data-faults={faults.total().to_string()}
                                title={self.l10n.msg("peers-faults-hint", &crate::l10n::args([
                                    ("lost", faults.lost),
                                    ("late", faults.late),
                                    ("dropped", faults.dropped),
                                ]))}
                            >
                                {self.l10n.msg("peers-faults", &crate::l10n::args([
                                    ("count", faults.total()),
                                ]))}
                            </span>
                        }

                        if let Some(address) = reading {
                            <span class="form-reading" data-test="peer-address">{address}</span>
                        }

                        <button
                            class="btn danger"
                            data-test="peer-remove"
                            title={self.l10n.text("peers-remove")}
                            onclick={remove}
                        >
                            <span class="icon trash" />
                        </button>
                    </span>
                </div>
            }
        });

        let draft = &self.peer_draft;
        let ready = draft.peer().is_some();

        let onaddress = link.callback(|e: Event| {
            let input: HtmlInputElement = e.target_unchecked_into();
            Msg::SetPeerDraft(PeerField::Address, input.value())
        });

        let onkey = link.callback(|e: Event| {
            let input: HtmlInputElement = e.target_unchecked_into();
            Msg::SetPeerDraft(PeerField::Key, input.value())
        });

        let onname = link.callback(|e: Event| {
            let input: HtmlInputElement = e.target_unchecked_into();
            Msg::SetPeerDraft(PeerField::Name, input.value())
        });

        html! {
            <div class="form">
                <Note
                    text={self.l10n.text("peers-hint")}
                    detail={self.l10n.text("peers-hint-detail")}
                />

                // Said on the page and not only in the manual, because a
                // credential trusted for more than it is worth is worse than
                // none: nobody puts a lock on a door they know is open, and
                // nobody leaves one open they think is locked.
                <div class="banner banner-warning form-wide" data-test="peers-trust">
                    {self.l10n.text("peers-trust")}
                    <Help text={self.l10n.text("peers-trust-detail")} />
                </div>

                {own_key}
                {datagrams}
                {datagram_host}
                {datagram_port}

                if unbound {
                    // Under the two settings it is about rather than at the top
                    // of the page: what it is telling you to look at is the
                    // address and the port, and a banner above them would be
                    // pointing backwards.
                    <div class="banner banner-warning form-wide" data-test="peers-udp-unbound">
                        {self.l10n.text("peers-udp-unbound")}
                        <Help text={self.l10n.text("peers-udp-unbound-detail")} />
                    </div>
                }

                {jitter}

                <div class="form-heading">{self.l10n.text("peers-joined")}</div>
                {for rows}

                {self.field("peers-add-address", "peers-add-address-hint", html! {
                    <input
                        class="input-text"
                        type="text"
                        data-test="peer-add-address"
                        placeholder="mixer:8140"
                        value={draft.address.clone()}
                        onchange={onaddress}
                    />
                })}

                {self.field("peers-add-key", "peers-add-key-hint", html! {
                    <input
                        class="input-text"
                        type="text"
                        data-test="peer-add-key"
                        value={draft.key.clone()}
                        onchange={onkey}
                    />
                })}

                {self.field("peers-add-name", "peers-add-name-hint", html! {
                    <div class="form-reading-row">
                        <input
                            class="input-text"
                            type="text"
                            data-test="peer-add-name"
                            value={draft.name.clone()}
                            onchange={onname}
                        />

                        <button
                            type="button"
                            class="btn btn-primary"
                            data-test="peer-add"
                            disabled={!ready}
                            onclick={link.callback(|_: MouseEvent| Msg::AddPeer)}
                        >
                            <span class="icon plus" aria-hidden="true" />
                            <span>{self.l10n.text("peers-add")}</span>
                        </button>
                    </div>
                })}
            </div>
        }
    }

    /// Every peer this machine is joined to, in a stable order.
    fn peers(&self) -> Vec<(api::PeerId, api::Peer)> {
        let mut peers = self
            .global
            .configs()
            .borrow()
            .iter()
            .filter_map(|(key, payload)| {
                Some((api::Peer::id_of(key)?, api::Peer::decode(payload)?))
            })
            .collect::<Vec<_>>();

        peers.sort_by_key(|(id, _)| *id);
        peers
    }

    fn server_page(&self, ctx: &Context<Self>) -> Html {
        let props = ctx.props();
        let link = ctx.link();

        let server = self.global.server().borrow();

        let stored = props.server.bind.clone();
        let bind = stored.clone().unwrap_or_else(api::Bind::local);

        // The list itself belongs to the menu, which is the same menu the UDP
        // setting opens. What is left here is the one line saying where livemix
        // is being asked to listen, and the press that opens it.
        let host_menu = self.host_menu.then(|| {
            html! {
                <AddressMenu
                    host={bind.host.clone()}
                    addresses={server.addresses.clone()}
                    prompt={self.l10n.text("server-address")}
                    anchor={self.host_anchor.clone()}
                    test="server-host"
                    on_pick={link.callback(Msg::SetHost)}
                    on_close={link.callback(|()| Msg::HostMenu(false))}
                />
            }
        });

        // What the button says is the address itself rather than the name of the
        // choice that picked it. A row is read as a name against a number in the
        // menu, but the setting standing alone on the page is the number: it is
        // what somebody checks against a bookmark, and "All interfaces" is not
        // something that can be checked against anything.
        let host_button = html! {
            <>
                <button
                    ref={self.host_anchor.clone()}
                    type="button"
                    class="btn"
                    data-test="server-host"
                    onclick={link.callback(|_: MouseEvent| Msg::HostMenu(true))}
                >
                    <span class="icon globe-alt" aria-hidden="true" />
                    <span class="form-reading">{bind.host.clone()}</span>
                </button>
                {host_menu}
            </>
        };

        let auto = bind.is_random();

        // What the Fixed row's field holds. Whatever is already set, unless
        // nothing is, and then the port livemix used to have, which is as good
        // a starting point as any and is the number an old bookmark holds.
        let fixed = if auto { SUGGESTED_PORT } else { bind.port };

        let onport = link.callback(move |e: Event| {
            let input: HtmlInputElement = e.target_unchecked_into();
            // Something that is not a number leaves the port where it was.
            // Refusing it outright would need somewhere to say so, and there is
            // nothing wrong here that the field not having changed does not say.
            let port = input.value().trim().parse::<u16>().unwrap_or(fixed);
            Msg::SetPort(Some(port))
        });

        let port_field = html! {
            <input
                class="input-text input-short"
                type="number"
                min="1"
                max="65535"
                data-test="server-port-value"
                value={fixed.to_string()}
                onchange={onport}
            />
        };

        // livemix has no authentication of any kind, so this is not a footnote:
        // anything that can reach the address can mix, mute and reconfigure the
        // audio on this machine.
        let warning = (!bind.is_local()).then(|| {
            html! {
                <div class="banner banner-warning form-wide" data-test="server-remote-warning">
                    {self.l10n.text("server-remote-warning")}
                    <Help text={self.l10n.text("server-remote-warning-detail")} />
                </div>
            }
        });

        // Nothing stored is not the same as `localhost:0` stored, even though
        // the controls above show the same thing for both: one is livemix's own
        // default and moves if that default ever does, the other is a decision.
        let unset = stored.is_none().then(|| {
            html! {
                <Note
                    class="form-wide"
                    test="server-unset"
                    text={self.l10n.text("server-unset")}
                    detail={self.l10n.text("server-unset-detail")}
                />
            }
        });

        // **Both halves of the row, and either can be waiting.** The address is
        // one thing this process started with and what it *is* is another, so a
        // change to either is what the button below applies.
        //
        // The address is compared against what is *in force* rather than against
        // what this process was launched with. The two used to be the same thing
        // — the socket was bound once at startup and could not move — and they
        // are not any more: an address that has been moved to is applied and its
        // launch value is history, so comparing against that would report every
        // address as waiting for a restart forever once one had been changed.
        //
        // What it still catches is the case worth catching: an address that
        // could not be bound leaves the setting in force at the one still being
        // served, so stored and in-force disagree and the row says so. A restart
        // is a fair remedy for that, which is why it shares the button with the
        // satellite half rather than needing one of its own.
        let pending = stored != server.binding || ctx.props().server.satellite != server.satellite;

        let satellite = {
            let on = ctx.props().server.satellite;

            self.field(
                "server-satellite",
                "server-satellite-hint",
                html! {
                    <button
                        type="button"
                        class="btn"
                        data-test="server-satellite"
                        aria-pressed={on.to_string()}
                        onclick={link.callback(move |_: MouseEvent| Msg::SetSatellite(!on))}
                    >
                        {self.l10n.text("server-satellite")}
                    </button>
                },
            )
        };

        let action = match &self.restarting {
            Some(Restarting::Following(origin)) => Some(html! {
                <span class="form-value" data-test="server-restarting">
                    {self.l10n.msg("server-restarting", &args([("url", origin.clone())]))}
                </span>
            }),
            // Nothing is watching for it, because there is nothing to watch:
            // said plainly rather than by leaving a page that never moves.
            Some(Restarting::Lost) => Some(html! {
                <span class="form-value" data-test="server-restarting">
                    {self.l10n.text("server-restarting-lost")}
                </span>
            }),
            None if pending => Some(html! {
                <>
                    <button
                        type="button"
                        class="btn btn-primary"
                        data-test="server-apply"
                        onclick={link.callback(|_: MouseEvent| Msg::ApplyRestart)}
                    >
                        <span class="icon arrow-path" aria-hidden="true" />
                        <span>{self.l10n.text("server-apply")}</span>
                    </button>
                    <span class="form-hint">{self.follow_hint(ctx, &stored)}</span>
                </>
            }),
            None => None,
        };

        let pending_field =
            action.map(|action| self.field("server-pending", "server-pending-hint", action));

        // **The path *and* a button, rather than either alone.** The button opens
        // the folder on the machine livemix is running on, which is the answer
        // when this page is open there — and the wrong machine entirely when it
        // is not, since livemix is reachable over the network. The path is what
        // makes the other case answerable at all.
        let logs = server.logs.clone().map(|path| {
            self.field(
                "server-logs",
                "server-logs-hint",
                html! {
                    <div class="form-reading-row">
                        // The same monospace reading the tracks directory is
                        // shown in, since it is the same kind of answer: a path
                        // the server resolved, which may have to be typed
                        // somewhere else.
                        <span class="form-reading" data-test="server-logs">{path}</span>
                        <button
                            type="button"
                            class="btn"
                            data-test="server-logs-open"
                            onclick={link.callback(|_: MouseEvent| Msg::OpenLogs)}
                        >
                            <span class="icon folder-open" aria-hidden="true" />
                            <span>{self.l10n.text("server-logs-open")}</span>
                        </button>
                    </div>
                },
            )
        });

        html! {
            <div class="form">
                <Note
                    text={self.l10n.text("server-hint")}
                    detail={self.l10n.text("server-hint-detail")}
                />

                {self.setting(
                    "server-address",
                    "server-address-hint",
                    host_button,
                    Some(link.callback(|()| Msg::ClearBind)),
                )}

                {self.field("server-port", "server-port-hint", html! {
                    <div class="segmented-column segmented-table" data-test="server-port">
                        {self.choice(
                            self.l10n.text("server-port-auto"),
                            auto,
                            link.callback(|()| Msg::SetPort(None)),
                        )}
                        {self.choice_field(
                            self.l10n.text("server-port-fixed"),
                            !auto,
                            link.callback(move |()| Msg::SetPort(Some(fixed))),
                            port_field,
                        )}
                    </div>
                })}

                {warning}
                {unset}

                {self.reading("server-bound", server.bound.clone())}

                {logs}

                {satellite}
                {pending_field}
            </div>
        }
    }

    /// What pressing apply will do to this page, said before it is pressed.
    ///
    /// Three answers, because there are three cases and they are not shades of
    /// each other: livemix comes back somewhere this page can be sent, it comes
    /// back on a port nothing can know in advance, or the stored address is
    /// being given up and what stands instead is a command line no browser has
    /// ever seen.
    fn follow_hint(&self, ctx: &Context<Self>, stored: &Option<api::Bind>) -> AttrValue {
        let Some(bind) = stored else {
            return self.l10n.text("server-follow-command-line");
        };

        if bind.is_random() {
            return self.l10n.text("server-follow-random");
        }

        match self.restart_origin(ctx) {
            Some(origin) => {
                AttrValue::from(self.l10n.msg("server-follow", &args([("url", origin)])))
            }
            None => self.l10n.text("server-follow-random"),
        }
    }

    /// Where livemix is expected to come back, as a whole origin this page can
    /// be sent to, or `None` if that cannot be worked out from here.
    fn restart_origin(&self, ctx: &Context<Self>) -> Option<String> {
        let bind = ctx.props().server.bind.as_ref()?;

        // A port the machine picks is one nothing knows until it has been
        // picked, and the server that would have said is the one restarting.
        if bind.is_random() {
            return None;
        }

        // A wildcard is not somewhere a browser can be sent. It is also not a
        // move as far as this page is concerned: a server listening on every
        // interface is still listening on the one this page arrived over.
        let host = if is_wildcard(&bind.host) {
            crate::ui::current_host()?
        } else {
            bind.host.clone()
        };

        let host = if host.contains(':') {
            format!("[{host}]")
        } else {
            host
        };

        Some(format!(
            "{}{host}:{}",
            crate::ui::current_scheme(),
            bind.port
        ))
    }

    /// How soloing listens.
    ///
    /// One setting for the whole machine, because the monitor is a physical
    /// output somebody is wearing: a cue that meant pre-fader through one
    /// session and post-fader through another would be answering a different
    /// question depending on who pressed it. Solo safe is the exception, and is
    /// per-strip, so it is set on the strip.
    ///
    /// Which outputs the cue is heard on is *not* set here: a monitor is a
    /// property of the port, set on the port, like everything else a port is.
    /// What this page does is say which ports currently are ones, because that
    /// is what `Auto` reads to decide between a cue and an in-place solo, and
    /// there would otherwise be nowhere that says so.
    fn solo_page(&self, ctx: &Context<Self>) -> Html {
        let solo = ctx.props().solo;
        let link = ctx.link();

        let ports = self.global.ports().borrow();

        let monitors = ports
            .values()
            .filter(|p| matches!(p.direction, Direction::Output) && p.monitor)
            .map(|p| {
                html! {
                    <span class="member-token port-token" style={p.style.port_style()}>
                        {p.name.clone()}
                    </span>
                }
            })
            .collect::<Vec<_>>();

        // The same question `SoloMode::Auto` asks, off the same list, so the
        // page cannot say one thing while the audio backend does another.
        let has_monitor = !monitors.is_empty();

        let monitors = if monitors.is_empty() {
            html! {
                <Note
                    test="solo-no-monitors"
                    text={self.l10n.text("solo-no-monitors")}
                    detail={self.l10n.text("solo-no-monitors-detail")}
                />
            }
        } else {
            html! {
                <span class="member-preview" data-test="solo-monitors">{for monitors}</span>
            }
        };

        let modes = SoloMode::ALL
            .into_iter()
            .map(|mode| Choice::new(mode, self.l10n.text(mode_label(mode))))
            .collect::<Vec<_>>();

        // `Auto` is the one mode whose meaning depends on the machine, and the
        // surprise in it is that flagging an output as a monitor silently
        // changes what solo does. Saying which of the two is actually in force
        // is what turns that from a surprise into a setting.
        let in_force = matches!(solo.mode, SoloMode::Auto).then(|| {
            let routing = solo.mode.resolve(has_monitor);

            html! {
                <span class="form-hint" data-test="solo-mode-in-force">
                    {self.l10n.msg("solo-mode-in-force", &args([
                        ("mode", self.l10n.text(routing_label(routing)).to_string()),
                    ]))}
                </span>
            }
        });

        // In place there is no cue to trim (a soloed strip is heard at the
        // level it is mixed at), so the control is not there rather than there
        // and doing nothing. A dead control asks to be read and then answers
        // nothing, which is the same complaint a strip's missing buttons answer.
        // What a double-click on any of these puts back. Read off the one
        // `Default` the payload itself is decoded against, rather than restated
        // here, so a default that moves cannot leave the reset pointing at what
        // it used to be.
        let fresh = SoloConfig::default();

        let level_field = (!solo.mode.resolve(has_monitor).is_in_place()).then(|| {
            self.setting(
                "solo-level",
                "solo-level-hint",
                db_range(
                    "solo-level",
                    SoloConfig::MIN_LEVEL_DB as i32,
                    SoloConfig::MAX_LEVEL_DB as i32,
                    solo.level_db.round() as i32,
                    false,
                    link.callback(Msg::SetSoloLevel),
                ),
                Some(link.callback(move |()| Msg::SetSoloLevel(fresh.level_db.round() as i32))),
            )
        });

        html! {
            <div class="form">
                <Note
                    text={self.l10n.text("solo-hint")}
                    detail={self.l10n.text("solo-hint-detail")}
                />

                // The same control every other closed choice on these pages is,
                // and the reading under it is what `Auto` resolved to; see
                // `Settings::chooser`, which is this said in one call for the
                // rows that have nothing under them.
                {self.setting("solo-mode", "solo-mode-hint", html! {
                    <>
                        <Select<SoloMode>
                            current={solo.mode}
                            options={modes}
                            prompt={self.l10n.text("solo-mode")}
                            help={self.l10n.text("solo-mode-hint")}
                            test="solo-mode"
                            onchange={link.callback(Msg::SetSoloMode)} />
                        {in_force}
                    </>
                }, Some(link.callback(move |()| Msg::SetSoloMode(fresh.mode))))}

                // The same button the strip's own tap is, and the same menu
                // behind it: it is the same four points on the same strip, so a
                // second way of naming them here would be two vocabularies for
                // one set of places.
                {self.setting("solo-tap", "solo-tap-hint", html! {
                    <TapSelect
                        current={solo.insertion}
                        prompt={self.l10n.text("solo-tap")}
                        test="solo-tap"
                        onchange={link.callback(Msg::SetSolo)} />
                }, Some(link.callback(move |()| Msg::SetSolo(fresh.insertion))))}

                {self.setting(
                    "solo-mute",
                    "solo-mute-hint",
                    self.switch(
                        "solo-mute",
                        solo.ignores_mute,
                        link.callback(Msg::SetSoloIgnoresMute),
                    ),
                    Some(link.callback(move |()| Msg::SetSoloIgnoresMute(fresh.ignores_mute))),
                )}

                {self.setting(
                    "solo-exclusive",
                    "solo-exclusive-hint",
                    self.switch(
                        "solo-exclusive",
                        solo.exclusive,
                        link.callback(Msg::SetSoloExclusive),
                    ),
                    Some(link.callback(move |()| Msg::SetSoloExclusive(fresh.exclusive))),
                )}

                {self.setting("solo-dim", "solo-dim-hint", db_range(
                    "solo-dim",
                    DIM_FLOOR_DB,
                    0,
                    dim_to_knob(solo.dim_db),
                    true,
                    link.callback(Msg::SetSoloDim),
                ), Some(link.callback(move |()| Msg::SetSoloDim(dim_to_knob(fresh.dim_db)))))}

                {level_field}

                {self.field("solo-monitors", "solo-monitors-hint", monitors)}
            </div>
        }
    }

    /// How the surface is arranged, which is not set here: it is set by moving
    /// windows about. What this page offers is the one thing moving windows
    /// cannot do, which is to give the whole arrangement up at once.
    ///
    /// The settings window is itself part of that arrangement, so a reset takes
    /// this page off the screen with everything else. That is the confirmation.
    /// Where recordings are written.
    ///
    /// One setting and one reading, and the difference between them is the whole
    /// of what the page has to say: what has been *chosen*, which may be
    /// nothing, and what livemix is actually writing into, which it resolved
    /// against this machine. A page that showed only the first would leave the
    /// default a mystery; one that showed only the second would make a choice
    /// look like a fact.
    /// Which MIDI devices this desk listens to, and as what.
    ///
    /// **Two lists, and the order matters.** What is already named comes first,
    /// because that is what somebody arriving here is usually coming to change;
    /// what the graph is currently offering comes second, as the thing to add
    /// from. A device that is named *and* present appears once, in the first
    /// list, marked as being there.
    ///
    /// A named device whose rule matches nothing stays in the first list, drawn
    /// as absent. That is the whole point of naming one by rule: coiling the
    /// cable is not the mixer forgetting a control surface.
    fn midi_page(&self, ctx: &Context<Self>) -> Html {
        let link = ctx.link();
        let devices = self.midi_devices();

        // Which of the graph's MIDI devices some named device already matches,
        // so a device is offered to add exactly once and never when it is
        // already there.
        let offers = self.midi_offers();

        let named = devices.iter().map(|(id, device)| {
            let id = *id;

            // What it is called: whatever it was named, else what the device it
            // matches calls itself, else the rule. The last is not a name and
            // reads like what it is — but a row with nothing in it is worse.
            let present = offers.iter().find(|offer| offer.matched(&device.rule));

            let name = device
                .name
                .clone()
                .or_else(|| present.map(|offer| offer.label.clone()))
                .unwrap_or_else(|| device.rule.to_string());

            let role = link.callback(move |role| Msg::SetMidiRole(id, role));
            let remove = link.callback(move |_: MouseEvent| Msg::RemoveMidiDevice(id));
            let restore = link.callback(move |_: MouseEvent| Msg::RestoreMidiDevice(id));

            // **Retired is not the same absence as unplugged, and the row must
            // not say it the same way.** Unplugged is a fact about the graph
            // this second, nobody chose it, and the device is expected back —
            // that is the warning triangle below. This is a choice somebody
            // made, it persists, and the device is not coming back on its own.
            // Drawing them alike would make pressing remove indistinguishable
            // from switching a keyboard off.
            //
            // Said in the markup rather than in a stylesheet, for now: the
            // visual treatment is a follow-up item and `crates/web/style` is
            // somebody else's this week. `data-gone` is what a test asserts on
            // and what that item will hang a rule off.
            let gone = device.gone;

            // Only on a surface: a port is a channel, and what a channel carries
            // is the mix's business rather than something to be told about. Held
            // through a role change rather than cleared, because somebody who
            // switches a device to a port and back has not changed their mind
            // about whether it has motors.
            let feedback = (device.role == api::MidiRole::Surface).then(|| {
                let onchange = link.callback(move |on| Msg::SetMidiFeedback(id, on));

                html! {
                    <Switch
                        check=true
                        on={device.feedback}
                        label={self.l10n.text("midi-feedback")}
                        title={self.l10n.text("midi-feedback-hint")}
                        test="midi-feedback"
                        {onchange}
                    />
                }
            });

            // Only on a surface, and for a different reason than feedback is: a
            // shared device arrives with its identity on it, which is the one
            // form a mapping can be learned against, and that is what sharing is
            // *for*. An instrument crossing a link is what wiring is for — its
            // notes are a signal, and a signal has somewhere to arrive already.
            //
            // Held through a role change rather than cleared, for the reason
            // feedback is held: switching a device to a port and back is not
            // changing your mind about who may listen to it.
            let advertise = (device.role == api::MidiRole::Surface).then(|| {
                let onchange = link.callback(move |on| Msg::SetMidiAdvertise(id, on));

                html! {
                    <Switch
                        check=true
                        on={device.advertise}
                        label={self.l10n.text("midi-advertise")}
                        title={self.l10n.text("midi-advertise-hint")}
                        test="midi-advertise"
                        {onchange}
                    />
                }
            });

            let roles = api::MidiRole::ALL.into_iter().map(|which| {
                let role = role.clone();

                html! {
                    <button
                        class="btn"
                        aria-pressed={(device.role == which).to_string()}
                        data-test={format!("midi-role-{which}")}
                        onclick={role.reform(move |_: MouseEvent| which)}
                    >
                        {self.l10n.text(match which {
                            api::MidiRole::Surface => "midi-role-surface",
                            api::MidiRole::Port => "midi-role-port",
                        })}
                    </button>
                }
            });

            html! {
                <div class="form-field" data-test="midi-device" data-gone={gone.to_string()}>
                    <span class="form-label">
                        {name}
                        // Retired wins the label, because it explains the
                        // absence: a device nobody is listening to is not
                        // *also* worth reporting as unplugged, and saying both
                        // would read as two faults where there is one choice.
                        if gone {
                            <span
                                class="icon archive-box"
                                data-test="midi-device-gone"
                                title={self.l10n.text("midi-device-gone")}
                            />
                        } else if present.is_none() {
                            <span
                                class="icon exclamation-triangle warning"
                                title={self.l10n.text("midi-device-absent")}
                            />
                        }
                    </span>

                    // **A run of things, not a run of one thing's answers.** The
                    // role is a choice — one setting out of its possible values
                    // — and is joined; the motors, the sharing and the button
                    // that forgets the device are separate controls that happen
                    // to sit beside it. `.chips` is that distinction and it
                    // wraps, which is what a row of four controls has to do in a
                    // dock: joined into one `.segmented` they could only
                    // overflow, and before that they shrank until `Control
                    // surface` read `ur`.
                    <span class="form-value chips">
                        <span class="segmented">{for roles}</span>
                        {feedback}
                        {advertise}

                        // **Remove and restore are one control in two states**,
                        // rather than a remove button that stays pressable on a
                        // device already retired. Pressing it again would be a
                        // no-op that looks like a second removal.
                        if gone {
                            <button
                                class="btn"
                                data-test="midi-device-restore"
                                title={self.l10n.text("midi-device-restore")}
                                onclick={restore}
                            >
                                <span class="icon arrow-uturn-left" />
                            </button>
                        } else {
                            <button
                                class="btn"
                                data-test="midi-device-remove"
                                title={self.l10n.text("midi-device-remove")}
                                onclick={remove}
                            >
                                <span class="icon trash" />
                            </button>
                        }
                    </span>
                </div>
            }
        });

        // Everything the graph is offering that nothing already names.
        //
        // **A retired device still counts as naming its hardware, and this must
        // not be "fixed" to skip one.** Excluding gone rows here would offer the
        // same keyboard to add again, and adding mints a fresh identifier — which
        // is exactly how every mapping came to be orphaned in the first place.
        // A retired device is restored, not re-added; that is what keeps the id,
        // and the id is what the mappings name. See `api::MidiDevice::gone`.
        let offered = offers
            .iter()
            .filter(|offer| !devices.iter().any(|(_, d)| offer.matched(&d.rule)))
            .map(|offer| {
                let label = offer.label.clone();

                // A device the graph gives nothing stable to name is offered
                // unpressable rather than left out: what is on the machine is
                // what this list is for.
                let onclick = offer.rule.clone().map(|rule| {
                    link.callback(move |_: MouseEvent| Msg::AddMidiDevice(rule.clone()))
                });

                html! {
                    <div class="form-field" data-test="midi-offered">
                        <span class="form-label">{label}</span>

                        <span class="form-value">
                            <button
                                class="btn"
                                data-test="midi-device-add"
                                disabled={onclick.is_none()}
                                onclick={onclick.unwrap_or_default()}
                            >
                                {self.l10n.text("midi-device-add")}
                            </button>
                        </span>
                    </div>
                }
            })
            .collect::<Vec<_>>();

        // And everything another machine is sharing, which is a device like the
        // ones above rather than a second kind of thing: it is taken up here,
        // given a role there, and learned against exactly as a local one is.
        let shared = self
            .global
            .shared_devices()
            .borrow()
            .iter()
            .map(|device| self.shared_device(ctx, device))
            .collect::<Vec<_>>();

        html! {
            <div class="form">
                <Note
                    text={self.l10n.text("midi-hint")}
                    detail={self.l10n.text("midi-hint-detail")}
                />

                if devices.is_empty() {
                    <Note text={self.l10n.text("midi-none-named")} />
                } else {
                    {for named}
                }

                <h3 class="form-heading">{self.l10n.text("midi-offered-title")}</h3>

                if offered.is_empty() {
                    <Note text={self.l10n.text("midi-none-offered")} />
                } else {
                    {for offered}
                }

                <h3 class="form-heading">{self.l10n.text("midi-shared-title")}</h3>

                if shared.is_empty() {
                    <Note text={self.l10n.text("midi-none-shared")} />
                } else {
                    {for shared}
                }
            </div>
        }
    }

    /// One editor for every field of a subscription, for the reason
    /// [`Self::edit_midi_device`] is one: read the row back, move one thing,
    /// write the whole row. Answers whether anything moved, so a press that
    /// changes nothing is not a write and not a redraw.
    ///
    /// A row that is not there is not written: taking a device up is the press
    /// above, and moving a field of something nobody has taken up would put a
    /// subscription there by a side door.
    fn edit_subscription(
        &self,
        machine: api::MachineId,
        device: api::MidiDeviceId,
        edit: impl FnOnce(&mut api::Subscription) -> bool,
    ) -> bool {
        let key = api::Subscription::key(machine, device);

        let Some(mut subscription) = self
            .global
            .configs()
            .borrow()
            .get(&key)
            .and_then(api::Subscription::decode)
        else {
            return false;
        };

        if !edit(&mut subscription) {
            return false;
        }

        let Some(payload) = subscription.encode() else {
            return false;
        };

        self.global
            .set_config(key, payload, api::Subscription::SCOPE);
        true
    }

    /// One editor for every field of this machine's own peer row, for the reason
    /// [`Self::edit_midi_device`] is one: read the row back, move one thing,
    /// write the whole row. Several settings share this row, so an editor that
    /// built a fresh one would be a press on either clobbering the other.
    fn edit_peer_config(&self, edit: impl FnOnce(&mut api::PeerConfig) -> bool) -> bool {
        let mut mine = self
            .global
            .configs()
            .borrow()
            .get(&api::PeerConfig::KEY)
            .and_then(api::PeerConfig::decode)
            .unwrap_or_default();

        if !edit(&mut mine) {
            return false;
        }

        let Some(payload) = mine.encode() else {
            return false;
        };

        self.global
            .set_config(api::PeerConfig::KEY, payload, api::PeerConfig::SCOPE);

        true
    }

    /// What this machine *is*, as the machines it is joined to know it.
    ///
    /// Read out of the same row the key is in, because that is where the server
    /// puts it: what a shared device says about who drives it is one of these,
    /// and this is how the page tells "somebody" from "you".
    fn machine(&self) -> Option<api::MachineId> {
        self.global
            .configs()
            .borrow()
            .get(&api::PeerConfig::KEY)
            .and_then(api::PeerConfig::decode)?
            .machine
    }

    /// One device another machine is sharing.
    ///
    /// Two presses, because they are two things to want: **listen**, which any
    /// number of machines may do, and **drive**, which exactly one may — two
    /// mixers with different mixes both feeding one motorised surface is the
    /// monitor engineer's desk, and the faders visibly fight. Who holds the
    /// second is the sharing end's answer, restated to everybody, so this draws
    /// what it was told rather than what it asked for.
    fn shared_device(&self, ctx: &Context<Self>, device: &api::SharedDevice) -> Html {
        let link = ctx.link();
        let key = api::Subscription::key(device.machine, device.device);

        let subscription = self
            .global
            .configs()
            .borrow()
            .get(&key)
            .and_then(api::Subscription::decode);

        let machine = device.machine;
        let id = device.device;

        let listening = subscription.is_some();
        let listen = link.callback(move |on| Msg::Subscribe(machine, id, on));

        // Whether *this* machine is the one driving it, which is what the far
        // end said and not what this one asked for.
        let driving = subscription.is_some_and(|subscription| subscription.driving);
        let drive = link.callback(move |on| Msg::Drive(machine, id, on));

        // Held by somebody else, which is a state rather than a refusal: the
        // press is there and it is not this machine's to press. Read off what
        // was shared, so both subscribers draw the same thing.
        let taken = device
            .driven_by
            .is_some_and(|held| Some(held) != self.machine());

        html! {
            <div class="form-field" data-test="midi-shared">
                <span class="form-label">{device.name.clone()}</span>

                // Wrapping for the reason the device row above wraps: two
                // switches and nothing joined.
                <span class="form-value chips">
                    <Switch
                        check=true
                        on={listening}
                        label={self.l10n.text("midi-shared-listen")}
                        title={self.l10n.text("midi-shared-listen-hint")}
                        test="midi-shared-listen"
                        onchange={listen}
                    />

                    // Only where there is anything to drive. A device with no
                    // motors has nothing to be told, so a press on it would do
                    // nothing whoever held it.
                    if device.feedback {
                        <Switch
                            check=true
                            on={driving}
                            label={self.l10n.text("midi-shared-drive")}
                            disabled={taken || !listening}
                            title={self.l10n.text(match taken {
                                true => "midi-shared-drive-taken",
                                false => "midi-shared-drive-hint",
                            })}
                            test="midi-shared-drive"
                            onchange={drive}
                        />
                    }
                </span>
            </div>
        }
    }

    /// Every device this desk has been told about, in a stable order.
    ///
    /// Read out of the stored rows each time rather than kept decoded, for the
    /// reason the other pages read theirs: a settings page is drawn when
    /// somebody opens it, and a device is a row that changes when a person
    /// changes it.
    ///
    /// One editor for every field of a device, because they are one gesture
    /// apiece and the same three steps either way: read the row back, move one
    /// thing, write the whole row. Answers whether anything moved, so a press
    /// that changes nothing is not a write and not a redraw.
    /// Retire a device, or bring one back.
    ///
    /// **The one door for this, and it has to stay the one door.** Removing a
    /// device marks the row rather than dropping it, because a mapping names its
    /// device by the identifier this row is keyed by — deleting the row orphaned
    /// every mapping against an id nothing would ever match again. See
    /// [`api::MidiDevice::gone`].
    ///
    /// It is a method rather than two lines in the message handler because
    /// **there is a second caller coming**: the rules view is to edit a MIDI
    /// device's rule through a synthetic control port, and its own remove has to
    /// mean this and not `remove_config`. A second entry point that deleted
    /// would undo this decision silently, from somewhere nobody would think to
    /// look.
    fn retire_midi_device(&self, id: api::MidiDeviceId, gone: bool) -> bool {
        self.edit_midi_device(id, |device| {
            if device.gone == gone {
                return false;
            }

            device.gone = gone;
            true
        })
    }

    fn edit_midi_device(
        &self,
        id: api::MidiDeviceId,
        edit: impl FnOnce(&mut api::MidiDevice) -> bool,
    ) -> bool {
        let key = api::MidiDevice::key(id);

        let Some(mut device) = self
            .global
            .configs()
            .borrow()
            .get(&key)
            .and_then(api::MidiDevice::decode)
        else {
            return false;
        };

        if !edit(&mut device) {
            return false;
        }

        if let Some(payload) = device.encode() {
            self.global.set_config(key, payload, api::MidiDevice::SCOPE);
        }

        true
    }

    fn midi_devices(&self) -> Vec<(api::MidiDeviceId, api::MidiDevice)> {
        self.global
            .configs()
            .borrow()
            .iter()
            .filter_map(|(key, payload)| {
                Some((
                    api::MidiDevice::id_of(key)?,
                    api::MidiDevice::decode(payload)?,
                ))
            })
            .collect()
    }

    /// Every MIDI device the graph is offering, labelled as a person would
    /// recognise it and named by a rule that finds it again.
    ///
    /// [`midi_offers`] is the whole of it; this is that over the two maps the
    /// page happens to hold, so the answer can be tested against the shape of a
    /// graph without anything being plugged in.
    fn midi_offers(&self) -> Vec<MidiOffer> {
        let nodes = self.global.graph_nodes().borrow();
        let ports = self.global.graph_ports().borrow();
        midi_offers(nodes.values(), ports.values())
    }

    fn tracks_page(&self, ctx: &Context<Self>) -> Html {
        let link = ctx.link();
        let stored = ctx.props().tracks.directory.clone();

        let value = stored
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_default();

        // On change rather than on input, like the address field above and for
        // the same reason: a path is committed once it has been typed, and
        // storing every keystroke would write a row every other browser is
        // watching for each letter of it.
        let onchange = link.callback(Msg::SetTracksDirectory);
        let onreset = link.callback(|()| Msg::SetTracksDirectory(String::new()));

        let in_use = self.global.transport().borrow().directory.clone();

        html! {
            <div class="form">
                <Note
                    text={self.l10n.text("tracks-directory-hint")}
                    detail={self.l10n.text("tracks-directory-hint-detail")}
                />

                {self.setting(
                    "tracks-directory",
                    "tracks-directory-detail",
                    html! {
                        // Joined to the button that gives the path up, which is
                        // what says there *is* a default: a double-click on the
                        // row puts every other setting on these pages back, and
                        // in a text field that gesture selects a word instead.
                        <TextInput
                            test="tracks-directory"
                            placeholder={self.l10n.text("tracks-directory-default")}
                            reset_title={self.l10n.text("tracks-directory-reset")}
                            {value}
                            {onreset}
                            {onchange}
                        />
                    },
                    Some(link.callback(|()| Msg::SetTracksDirectory(String::new()))),
                )}

                // What is actually being written into, which is the answer when
                // nothing has been chosen and the confirmation when something
                // has. Empty on a machine with no data directory at all, where
                // recording is simply unavailable.
                {self.field("tracks-directory-in-use", "tracks-directory-in-use-hint", html! {
                    <span class="form-reading" data-test="tracks-directory-in-use">
                        {if in_use.is_empty() {
                            self.l10n.text("tracks-directory-none").to_string()
                        } else {
                            in_use
                        }}
                    </span>
                })}

                <div class="form-rule" />

                // A zoom has to hold something still, and which of the two is
                // right depends on what the hand is doing rather than on
                // anything livemix can work out; see `api::ZoomFocus`.
                {self.chooser("tracks-zoom-focus", "tracks-zoom-focus-hint",
                    self.named(api::ZoomFocus::ALL, |focus| match focus {
                        api::ZoomFocus::Playhead => "tracks-zoom-focus-playhead",
                        api::ZoomFocus::Pointer => "tracks-zoom-focus-pointer",
                    }),
                    ctx.props().tracks.zoom_focus,
                    link.callback(Msg::SetZoomFocus),
                    link.callback(|()| {
                        Msg::SetZoomFocus(api::TracksConfig::default().zoom_focus)
                    }))}

                // Rehearsing a passage against editing one; see
                // `api::TracksConfig::return_on_stop`.
                {self.setting(
                    "tracks-return",
                    "tracks-return-hint",
                    self.switch(
                        "tracks-return",
                        ctx.props().tracks.return_on_stop,
                        link.callback(Msg::SetReturnOnStop),
                    ),
                    Some(link.callback(|()| {
                        Msg::SetReturnOnStop(api::TracksConfig::default().return_on_stop)
                    })),
                )}
            </div>
        }
    }

    fn layout_page(&self, ctx: &Context<Self>) -> Html {
        let themes = Theme::ALL
            .into_iter()
            .map(|theme| Choice::new(theme, self.l10n.text(theme.label())).key(theme.key()))
            .collect::<Vec<_>>();

        html! {
            <div class="form">
                <Note
                    text={self.l10n.text("layout-hint")}
                    detail={self.l10n.text("layout-hint-detail")}
                />

                // Which desk this is read on, beside the arrangement rather
                // than on a page of its own: both are what the *workspace*
                // looks like, both are the session's, and neither is a
                // question about audio.
                {self.chooser("theme", "theme-hint",
                    themes,
                    ctx.props().theme.theme,
                    ctx.link().callback(Msg::SetTheme),
                    ctx.link().callback(|()| Msg::SetTheme(Theme::default())))}

                {self.field("layout-reset", "layout-reset-hint", html! {
                    <button
                        type="button"
                        class="btn btn-danger"
                        data-test="layout-reset"
                        onclick={ctx.link().callback(|_: MouseEvent| Msg::ResetLayout)}
                    >
                        <span class="icon arrow-path" />
                        <span>{self.l10n.text("layout-reset-action")}</span>
                    </button>
                })}
            </div>
        }
    }

    fn autostart(&self) -> GlobalAutostart {
        *self.global.autostart().borrow()
    }

    /// One named setting, with its explanation beside its name, that has no
    /// default to be put back: a reading, a list of what is set elsewhere, or an
    /// action.
    fn field(&self, label: &str, hint: &str, control: Html) -> Html {
        self.setting(label, hint, control, None)
    }

    /// One named setting, restored to `reset` by a double-click anywhere in it.
    ///
    /// **The shape itself lives in [`form`]**, because these rows are no longer
    /// this window's alone: an analyzer draws the same settings beside the plot
    /// they are about. These four methods are what keep the page reading as it
    /// did — the `self.l10n` a page already holds, threaded through — rather
    /// than a vocabulary the two surfaces each have their own copy of.
    fn setting(&self, label: &str, hint: &str, control: Html, reset: Option<Callback<()>>) -> Html {
        form::setting(&self.l10n, label, hint, control, reset)
    }

    /// One reported value, named. A field of the page's own form rather than a
    /// row of a block set into it: what the graph reports and what livemix asks
    /// of it are the same shape, so they line up in the same two columns.
    fn reading(&self, label: &str, value: impl Into<AttrValue>) -> Html {
        self.named_reading(self.l10n.text(label), value)
    }

    /// [`Self::reading`] with the label already resolved, for a row whose name
    /// is not one fixed key — the clock page, which reads in the running
    /// backend's vocabulary. See [`Self::word`].
    fn named_reading(&self, label: AttrValue, value: impl Into<AttrValue>) -> Html {
        let value = value.into();

        html! {
            <div class="form-field">
                <span class="form-label">{label}</span>
                <span class="form-value">{value}</span>
            </div>
        }
    }

    /// A button per choice, with the current one marked. The same shape the
    /// insertion toggles on the per-strip dialog have, so every page in the
    /// application reads alike.
    ///
    /// The label is a word on most of them, and two elements where a row has two
    /// things to say at once (see [`Self::named_host`]). Those are the two cells
    /// of the run's own grid rather than anything the row arranges, so nothing
    /// here says which of them it is drawing: a row is what it holds, and
    /// `.segmented-table` is what lines it up with the rows around it.
    fn choice(&self, label: impl Into<Html>, active: bool, on_pick: Callback<()>) -> Html {
        let label = label.into();
        let onclick = on_pick.reform(|_: MouseEvent| ());

        html! {
            <button
                type="button"
                class={classes!("form-toggle", active.then_some("active"))}
                aria-pressed={active.to_string()}
                {onclick}
            >
                {label}
            </button>
        }
    }

    /// A setting that is on or off, as the one button it is; see
    /// [`Switch`], which is the control and the reasoning it carries.
    ///
    /// A row's worth of it, so the page reads as a list of settings rather than
    /// a list of markup: the row is named for what being on *does*, and what the
    /// two states mean is in the hint the label already carries.
    fn switch(&self, test: &'static str, on: bool, onchange: Callback<bool>) -> Html {
        html! { <Switch {on} {onchange} test={test} /> }
    }

    /// A choice and the field belonging to it, on one row: Custom with the
    /// address typed into it, Fixed with the port.
    ///
    /// The field is part of the row rather than something that appears under it
    /// once the row is picked, because the field is what the choice *means*. A
    /// Custom that is chosen here and filled in somewhere else is one question
    /// asked in two places, and the row that is always there to be typed into
    /// is also the one that says what picking it would do.
    ///
    /// The press is on the label inside the row and not on the row itself, so
    /// that a pointer aimed at the field is not also pressing the choice around
    /// it. That is what makes this a `<div>` wearing the toggle with a button
    /// inside it rather than the single element [`Self::choice`] renders: a
    /// `<button>` may not hold an `<input>`, and a row pressable anywhere would
    /// take the caret away from whoever was typing in it.
    ///
    /// It still wears `.form-toggle`, because the column it stands in joins its
    /// rows into one run by that class; a row styled some other way would be a
    /// row that had left the run. Its two elements are the same two cells every
    /// other row has, so the field begins exactly where the addresses above it
    /// do and ends where the row does.
    /// A setting whose answers are a closed list: one row, one button showing
    /// the answer, and the rest in the menu behind it.
    ///
    /// **The same control the tap point is** ([`Select`], which
    /// [`TapSelect`] is also built on). It was a run of every answer, which is a
    /// column of buttons all but one of which are always wrong, standing
    /// permanently in a form whose other rows are one control each — and it grew
    /// the form to the width of the longest name whether or not anybody was
    /// choosing. The strip settled that argument for tap points; this is the
    /// same answer given to every other closed choice on these pages, so a
    /// setting does not look like a different kind of question depending on
    /// which page it is on.
    ///
    /// The message key names the row, heads the menu and is what a browser test
    /// presses it by, which is the arrangement every other row here already has.
    /// The answers of a setting whose names are *words*, resolved against the
    /// language the page is being read in.
    fn named<T, const N: usize>(
        &self,
        all: [T; N],
        key: impl Fn(T) -> &'static str,
    ) -> Vec<Choice<T>>
    where
        T: Copy,
    {
        all.into_iter()
            .map(|value| Choice::new(value, self.l10n.text(key(value))))
            .collect()
    }

    fn chooser<T>(
        &self,
        key: &'static str,
        hint: &'static str,
        options: Vec<Choice<T>>,
        current: T,
        on_change: Callback<T>,
        reset: Callback<()>,
    ) -> Html
    where
        T: Copy + PartialEq + 'static,
    {
        form::chooser(&self.l10n, key, hint, options, current, on_change, reset)
    }

    /// [`Self::chooser`] for a set that is only *nearly* closed, which gets a
    /// field under its answers.
    ///
    /// One implementation with a thin forwarder rather than two helpers a prop
    /// apart: a near-copy is how two rows of one form come to disagree about what
    /// a choice looks like, which is `Select`'s own argument for existing.
    #[expect(clippy::too_many_arguments, reason = "a form row is what it holds")]
    fn chooser_with<T>(
        &self,
        key: &'static str,
        hint: &'static str,
        options: Vec<Choice<T>>,
        current: T,
        on_change: Callback<T>,
        reset: Callback<()>,
        extra: Option<Callback<Callback<()>, Html>>,
    ) -> Html
    where
        T: Copy + PartialEq + 'static,
    {
        form::chooser_with(
            &self.l10n, key, hint, options, current, on_change, reset, extra,
        )
    }

    fn choice_field(
        &self,
        label: impl Into<Html>,
        active: bool,
        on_pick: Callback<()>,
        field: Html,
    ) -> Html {
        let label = label.into();
        let onclick = on_pick.reform(|_: MouseEvent| ());

        html! {
            <div class={classes!("form-toggle", active.then_some("active"))}>
                <button
                    type="button"
                    class="form-toggle-label"
                    aria-pressed={active.to_string()}
                    {onclick}
                >
                    {label}
                </button>
                {field}
            </div>
        }
    }

    /// What the wanted size would mean, said in the units the choice is actually
    /// made in.
    ///
    /// See [`remedies`] for the two controls beside it.
    ///
    /// **`Auto` is two different answers and used to read as one.** On a graph it
    /// means leaving the negotiation alone; on a backend that opens its own
    /// devices it is livemix asking each of them for the shortest period they
    /// will take that is still safe on a general-purpose machine — which is not
    /// "leave it alone" at all, and is usually far shorter than the device's own
    /// default. Somebody reading the graph's sentence on Windows was being told
    /// the opposite of what happens.
    fn wanted_hint(&self, wanted: Option<u32>, rate: Option<u32>, shared: bool) -> AttrValue {
        let Some(wanted) = wanted else {
            return self.word("clock-auto-hint", shared);
        };

        match latency_ms(wanted, rate) {
            Some(ms) => AttrValue::from(self.l10n.msg(
                "clock-wanted-hint",
                &args([("frames", wanted.to_string()), ("ms", ms)]),
            )),
            None => self.l10n.text("clock-wanted-hint-no-rate"),
        }
    }

    /// Said when the wanted size is outside the window the graph reports it will
    /// negotiate.
    ///
    /// **A graph's, and only a graph's.** These limits are the daemon's answer
    /// about a size the whole machine shares; a backend that opens its own
    /// devices has a range per endpoint and no answer for the machine, so what
    /// stands in for this there is [`Settings::device_out_of_range`], said beside
    /// the device it is about.
    ///
    /// **A warning and not a correction.** Whether a size is reachable is a fact
    /// about the machine this minute — a daemon restarts with different limits —
    /// so the stored value is kept exactly as the chosen backend is when it will
    /// not start. What livemix does instead is say so. The hard bounds livemix
    /// itself cannot mix past are a different question and *are* clamped, in
    /// `GraphConfig`.
    fn out_of_range(&self, wanted: Option<u32>, clock: &api::GraphClockEvent) -> Option<Html> {
        let wanted = wanted?;
        let (min, max) = (clock.min_quantum?, clock.max_quantum?);

        if (min..=max).contains(&wanted) {
            return None;
        }

        let args = args([
            ("frames", wanted.to_string()),
            ("min", min.to_string()),
            ("max", max.to_string()),
        ]);

        Some(html! {
            <Note
                text={self.l10n.msg("clock-out-of-range", &args)}
                detail={self.l10n.msg("clock-out-of-range-detail", &args)}
            />
        })
    }

    /// The rate livemix asks for, as a row.
    ///
    /// **Both rate families are offered, because they are not interchangeable**
    /// (`GraphConfig::RATES`): 44.1k and its multiples are what most music is,
    /// 48k and its multiples are what video and every desktop audio stack default
    /// to, and a machine asked for one while its content is the other resamples
    /// everything. Which is the thing choosing a rate deliberately is *for*.
    ///
    /// A nearly closed set, so it gets a field under the answers exactly as the
    /// buffer size does — a machine may be at 37.8k for reasons of its own and a
    /// list cannot know it.
    fn rate_setting(&self, ctx: &Context<Self>, current: Option<u32>) -> Html {
        let link = ctx.link();

        let mut options = vec![Choice::new(None, self.l10n.text("clock-auto")).key("auto")];

        let hz = |rate: u32| {
            self.l10n
                .msg("clock-hz", &args([("rate", rate.to_string())]))
        };

        options.extend(
            GraphConfig::RATES
                .into_iter()
                .map(|rate| Choice::new(Some(rate), hz(rate)).key(rate.to_string())),
        );

        // Or a typed rate leaves the button naming nothing. `None` sorts first,
        // which is where Auto is already drawn.
        if let Some(rate) = current {
            include_current(&mut options, current, hz(rate), rate.to_string());
        }

        let extra = {
            let onchange = link.callback(|rate| Msg::SetRate(Some(rate)));

            Callback::from(move |close: Callback<()>| {
                let onchange = onchange.clone();

                let on_commit = Callback::from(move |rate: u32| {
                    close.emit(());
                    onchange.emit(rate);
                });

                html! {
                    <NumberField<u32>
                        value={current}
                        min={GraphConfig::MIN_RATE}
                        max={GraphConfig::MAX_RATE}
                        {on_commit}
                        title={AttrValue::from("Hz")}
                        test="clock-rate-custom"
                    />
                }
            })
        };

        self.chooser_with(
            "clock-wanted-rate",
            "clock-wanted-rate-hint",
            options,
            current,
            link.callback(Msg::SetRate),
            link.callback(|()| Msg::SetRate(GraphConfig::default().rate)),
            Some(extra),
        )
    }

    /// Said when a rate was asked for and something else is running.
    ///
    /// **The ordinary case rather than a fault**, which is why it is a hint and
    /// not a warning: a graph re-drives when it can, and a shared-mode engine
    /// refuses a rate outright while another application has it at something
    /// else. Reported rather than corrected, as everywhere else here — the stored
    /// answer outlives the machine that would not take it.
    fn rate_refused(
        &self,
        wanted: Option<u32>,
        clock: &api::GraphClockEvent,
        shared: bool,
    ) -> Option<Html> {
        let wanted = wanted?;
        let running = clock.rate?;

        if running == wanted {
            return None;
        }

        let args = args([
            ("rate", wanted.to_string()),
            ("running", running.to_string()),
        ]);
        let key = match shared {
            true => "clock-rate-refused",
            false => "clock-rate-refused-device",
        };

        Some(html! {
            <Note
                text={self.l10n.msg(key, &args)}
                detail={self.l10n.msg(&format!("{key}-detail"), &args)}
            />
        })
    }

    /// Store the meter settings. Nothing is drawn from this: the page is
    /// controlled, so what is shown is whatever comes back.
    fn store_meters(&mut self, ctx: &Context<Self>, next: MeterConfig) -> bool {
        if next == ctx.props().meters {
            return false;
        }

        // A payload that will not serialize is a bug rather than a user error,
        // and sending nothing is better than sending something unreadable back
        // to every client.
        let Some(payload) = next.encode() else {
            return false;
        };

        self.global
            .set_config(MeterConfig::KEY, payload, MeterConfig::SCOPE);

        false
    }

    /// Store how every analyzer is read. See [`Settings::store_meters`].
    fn store_analyzer(&mut self, ctx: &Context<Self>, next: AnalyzerConfig) -> bool {
        if next == ctx.props().analyzer {
            return false;
        }

        let Some(payload) = next.encode() else {
            return false;
        };

        self.global
            .set_config(AnalyzerConfig::KEY, payload, AnalyzerConfig::SCOPE);

        false
    }

    /// Store which desk this browser reads. See [`Settings::store_meters`].
    fn store_theme(&mut self, ctx: &Context<Self>, next: ThemeConfig) -> bool {
        if next == ctx.props().theme {
            return false;
        }

        let Some(payload) = next.encode() else {
            return false;
        };

        self.global
            .set_config(ThemeConfig::KEY, payload, ThemeConfig::SCOPE);

        false
    }

    /// Store how soloing listens. See [`Settings::store_meters`].
    fn store_solo(&mut self, ctx: &Context<Self>, next: SoloConfig) -> bool {
        if next == ctx.props().solo {
            return false;
        }

        let Some(payload) = next.encode() else {
            return false;
        };

        self.global
            .set_config(SoloConfig::KEY, payload, SoloConfig::SCOPE);

        false
    }

    /// Change one part of the stored address, starting from livemix's own
    /// default where nothing is stored yet.
    ///
    /// Read out of the props rather than kept here, so that an address arriving
    /// from another browser is what the next edit is built on: the two halves
    /// are set by two controls, and a host edited against a stale port would put
    /// the port back.
    fn store_bind(&mut self, ctx: &Context<Self>, edit: impl FnOnce(&mut api::Bind)) {
        let mut bind = ctx
            .props()
            .server
            .bind
            .clone()
            .unwrap_or_else(api::Bind::local);

        edit(&mut bind);

        self.store_server(
            ctx,
            api::ServerConfig {
                bind: Some(bind),
                ..ctx.props().server.clone()
            },
        );
    }

    /// Store the tracks settings, built from what is in the props.
    ///
    /// Read out of the props rather than kept here, for the reason
    /// [`Settings::store_bind`] gives: the two things in this envelope are set
    /// by two controls, and one edited against a stale copy of the other would
    /// put that other back.
    fn store_tracks(&mut self, ctx: &Context<Self>, next: api::TracksConfig) {
        if next == ctx.props().tracks {
            return;
        }

        if let Some(payload) = next.encode() {
            self.global
                .set_config(api::TracksConfig::KEY, payload, api::TracksConfig::SCOPE);
        }
    }

    /// Store where livemix should listen. Storing is emphatically not applying:
    /// see [`Settings::server_page`].
    fn store_server(&mut self, ctx: &Context<Self>, next: api::ServerConfig) {
        if next == ctx.props().server {
            return;
        }

        let Some(payload) = next.encode() else {
            return;
        };

        self.global
            .set_config(api::ServerConfig::KEY, payload, api::ServerConfig::SCOPE);
    }

    /// The device picker, and everything about whichever device it names.
    ///
    /// **The page has no preferred device, so it names none.** livemix is an N:N
    /// router: it opens every endpoint the desk is patched to, each with a range,
    /// a unit, a default and a rate of its own, and no one of them answers for
    /// the machine. What this section replaced was a row called "Clock device"
    /// naming the endpoint the cycle happens to be paced by — picked without
    /// anybody being asked — with that endpoint's default, range and rounding
    /// printed above it as though they were the machine's. Patching the main
    /// output somewhere else silently changed every one of those numbers.
    ///
    /// Every reading here is read off the named device's own graph node, where
    /// the backend publishes what *that* endpoint answered (see
    /// [`api::graph::period`]) — asked of every endpoint on the machine rather
    /// than of the one that happens to be carrying the cycle.
    ///
    /// **Only where livemix opens its own devices.** A graph has one quantum that
    /// every device on the machine runs to, so there is no second answer to put
    /// here and a picker would be offering to set something that does not exist.
    ///
    /// Two rows rather than a list as long as the machine's device count — the
    /// form is one control per row, and a picker is what turns a list into one.
    fn device_setting(&self, ctx: &Context<Self>, clock: &api::GraphClockEvent) -> Html {
        let link = ctx.link();
        let devices = self.devices(clock.backend);

        let heading = html! {
            <>
                <div class="form-rule" />
                <span class="form-heading">
                    {self.l10n.text("clock-devices")}
                    <Help text={self.l10n.text("clock-devices-hint")} />
                </span>
            </>
        };

        if devices.is_empty() {
            return html! {
                <>
                    {heading}
                    <span class="form-hint">{self.l10n.text("clock-device-none")}</span>
                </>
            };
        }

        // The row that stands for none of them, and where the section starts: a
        // device's readings are something to go looking for, and naming one
        // before it has been asked for would be the page picking an endpoint out
        // of a hat — which is the whole of what this section replaced.
        let mut options = vec![Choice::new(
            String::new(),
            self.l10n.text("clock-device-pick"),
        )];

        let stored = self.device_periods();

        for device in &devices {
            // **What it is, because the name does not say.** A sound card is
            // published twice — once to play into and once to read from — and
            // Windows gives both the same friendly name, so a list of
            // descriptions alone has the same row twice with nothing choosing
            // between them.
            let label = match device.role {
                Some(api::Role::Sink) => AttrValue::from(self.l10n.msg(
                    "clock-device-playback",
                    &args([("device", device.label.clone())]),
                )),
                Some(api::Role::Source) => AttrValue::from(self.l10n.msg(
                    "clock-device-capture",
                    &args([("device", device.label.clone())]),
                )),
                None => AttrValue::from(device.label.clone()),
            };

            // What it has been asked for, on the row that names it, so the
            // picker says which devices have an answer without being opened one
            // at a time.
            let label = match stored.get(&device.name) {
                Some(period) => AttrValue::from(self.l10n.msg(
                    "clock-device-at",
                    &args([
                        ("device", label.to_string()),
                        ("frames", period.to_string()),
                    ]),
                )),
                None => label,
            };

            options.push(Choice::new(device.name.clone(), label));
        }

        let picker = html! {
            <Select<String>
                current={self.device.clone()}
                {options}
                prompt={self.l10n.text("clock-device")}
                help={self.l10n.text("clock-device-hint")}
                test="clock-device"
                onchange={link.callback(Msg::PickDevice)}
            />
        };

        let picker = html! {
            <>
                {heading}
                {self.setting("clock-device", "clock-device-hint", picker, None)}
            </>
        };

        let Some(chosen) = devices.iter().find(|device| device.name == self.device) else {
            return picker;
        };

        let label = &chosen.label;

        // **This device's own rate, not the desk's.** Every period below is a
        // number of frames, and only a rate turns one into a time — and it is
        // this endpoint's engine rate that turns *these* frames into one. A
        // microphone at 44.1k beside speakers at 48k is the ordinary shape of a
        // laptop, and livemix asks the engine to convert between them.
        let rate = chosen.rate;

        // What this device says it will take, so its menu offers sizes it takes
        // rather than the powers of two everything else thinks in.
        let reports = chosen.periods;

        let wanted = stored.get(&chosen.name);
        let open = self.device_sizes_open;

        let menu = open.then(|| {
            html! {
                <BufferSizes
                    anchor={self.device_sizes_anchor.clone()}
                    quantum={wanted}
                    {rate}
                    periods={reports}
                    on_pick={link.callback(Msg::SetDevicePeriod)}
                    on_close={link.callback(|()| Msg::ToggleDeviceSizes(false))}
                />
            }
        });

        let size_label = match wanted {
            Some(period) => AttrValue::from(
                self.l10n
                    .msg("clock-frames", &args([("frames", period.to_string())])),
            ),
            // Not `Auto`, which on the desk's own row means livemix picking. Here
            // it means this device has no answer of its own and takes the desk's,
            // which is a different sentence and a number somebody can go and read
            // one row up.
            None => self.l10n.text("clock-device-desk"),
        };

        // **What this device is doing, and then what it will do.** The order the
        // desk's own rows are in, for the reason they are: a size that has been
        // asked for and a size that is running are two facts, and the first must
        // never be read as the second.
        //
        // Every one of them is `clock-unknown` where the device did not say,
        // rather than the row being absent — a machine older than
        // `IAudioClient3` answers none of the period questions, and a section
        // whose rows come and go is one nobody can tell "not asked" from "not
        // answered" in.
        let readings = html! {
            <>
                {self.reading("clock-device-running", match chosen.running {
                    Some(period) => frames(&self.l10n, Some(period), rate),
                    // Nothing is patched through it. It is still a device with a
                    // size to set — the size is what it will be opened at — so
                    // the row says why it is blank rather than saying nothing.
                    None => self.l10n.text("clock-device-closed"),
                })}

                // **The buffer audio actually moves through, which is not the
                // period above it.** The period is how often the device wakes
                // livemix; this is what that wake is served out of — captured
                // from or rendered into — and a shared-mode engine ordinarily
                // holds several periods' worth. It is the number somebody means
                // by "the buffer this device is using", and nothing on the page
                // said it: the size asked for and the period granted are both
                // above, and neither is it.
                {self.reading("clock-device-buffer", match chosen.buffer {
                    Some(buffer) => frames(&self.l10n, Some(buffer), rate),
                    None => self.l10n.text("clock-device-closed"),
                })}

                {self.reading("clock-device-rate", hz(&self.l10n, rate))}
                {self.reading("clock-device-channels", match chosen.channels {
                    Some(channels) => AttrValue::from(self.l10n.msg(
                        "clock-device-channels-value",
                        &args([("channels", channels.to_string())]),
                    )),
                    None => self.l10n.text("clock-unknown"),
                })}
                {self.reading("clock-device-default",
                    frames(&self.l10n, reports.map(|p| p.default), rate))}

                // **The range this device reports, and the unit that makes it a
                // list.** "128 to 480" on a device counting in 128s is three
                // sizes and not three hundred and fifty-three, which is what
                // somebody reads this row to find out when the menu does not
                // offer what they expected.
                {self.reading("clock-device-range", match reports {
                    Some(periods) => AttrValue::from(self.l10n.msg(
                        "clock-limits-value-step",
                        &args([
                            ("min", periods.min.to_string()),
                            ("max", periods.max.to_string()),
                            ("step", periods.fundamental.to_string()),
                        ]),
                    )),
                    None => self.l10n.text("clock-unknown"),
                })}
            </>
        };

        html! {
            <>
                {picker}
                {readings}

                <div
                    class="form-field"
                    title={self.l10n.text("settings-reset-hint")}
                    ondblclick={link.callback(|event: MouseEvent| {
                        event.prevent_default();
                        Msg::SetDevicePeriod(None)
                    })}
                >
                    <label class="form-label">
                        {self.l10n.text("clock-device-size")}
                        <Help text={AttrValue::from(self.l10n.msg(
                            "clock-device-size-hint",
                            &args([("device", label.clone())]),
                        ))} />
                    </label>
                    <button
                        ref={self.device_sizes_anchor.clone()}
                        type="button"
                        class="btn value-select fill"
                        aria-haspopup="menu"
                        aria-expanded={open.to_string()}
                        data-test="clock-device-size"
                        onclick={link.callback(move |_: MouseEvent| Msg::ToggleDeviceSizes(!open))}
                    >
                        <span class="fill">{size_label}</span>
                        <span class="icon chevron-down" />
                    </button>
                    {menu}
                </div>

                // **Beside the size they are about, which is this device's.**
                // They were said beside the desk's cycle, computed from whichever
                // endpoint the clock was taken off — so a warning about one
                // device's rounding stood over a number that device does not
                // decide. Out of range first: a size the device will not run is a
                // bigger fact than one it rounded.
                {self.device_out_of_range(wanted, reports)}
                {self.device_running(wanted, chosen.running, reports)}
            </>
        }
    }

    /// Said when the size asked of a device is outside what that device reports
    /// it will take.
    ///
    /// **A warning and not a correction.** Whether a size is reachable is a fact
    /// about this minute — a device that is not plugged in comes back — so the
    /// stored value is kept exactly as the chosen backend is when it will not
    /// start. What livemix does instead is say so. The hard bounds livemix itself
    /// cannot mix past are a different question and *are* clamped, in
    /// [`api::DevicePeriods`].
    fn device_out_of_range(
        &self,
        wanted: Option<u32>,
        reports: Option<api::graph::Periods>,
    ) -> Option<Html> {
        let wanted = wanted?;
        let periods = reports?;

        if (periods.min..=periods.max).contains(&wanted) {
            return None;
        }

        let args = args([
            ("frames", wanted.to_string()),
            ("min", periods.min.to_string()),
            ("max", periods.max.to_string()),
        ]);

        Some(html! {
            <Note
                text={self.l10n.msg("clock-device-out-of-range", &args)}
                detail={self.l10n.msg("clock-device-out-of-range-detail", &args)}
            />
        })
    }

    /// Said when a device is running at something other than the size asked of
    /// it, in whichever of the two ways that happens.
    ///
    /// **Read off what it is actually running, not off what it would run.** The
    /// backend publishes the period each open stream was granted, so this is a
    /// fact rather than a prediction — and where nothing is open there is no
    /// claim to make, which is why an unopened device says nothing here however
    /// odd the size asked of it. `clock-device-running` above is the row that
    /// answers for that case.
    ///
    /// Which sentence, and whether there is one at all, is
    /// [`device_running_hint`]: a rule about three numbers, kept out here so it
    /// can be checked without a browser.
    fn device_running(
        &self,
        wanted: Option<u32>,
        running: Option<u32>,
        reports: Option<api::graph::Periods>,
    ) -> Option<Html> {
        let wanted = wanted?;
        let running = running?;
        let hint = device_running_hint(wanted, running, reports)?;

        // The unit is only ever named by `clock-rounded`, which is the branch
        // that has one to name: a device that would not say what it counts in is
        // the other sentence by construction.
        let args = args([
            ("frames", wanted.to_string()),
            ("running", running.to_string()),
            (
                "fundamental",
                reports.map_or_else(String::new, |p| p.fundamental.to_string()),
            ),
        ]);

        Some(html! {
            <Note
                text={self.l10n.msg(hint, &args)}
                detail={self.l10n.msg(&format!("{hint}-detail"), &args)}
            />
        })
    }

    /// What each device has been asked to run at, as stored.
    ///
    /// Read out of the shared configuration rather than handed down as a prop,
    /// for the reason the patchbay read it that way: it is one row decoded in
    /// one place, and threading it through every window between here and the
    /// application root would be plumbing for a setting two pages read.
    fn device_periods(&self) -> api::DevicePeriods {
        self.global
            .configs()
            .borrow()
            .get(&api::DevicePeriods::KEY)
            .and_then(api::DevicePeriods::decode)
            .unwrap_or_default()
    }

    /// Every device livemix could open, as the picker lists them.
    fn devices(&self, backend: Option<api::AudioBackendKind>) -> Vec<Device> {
        devices_of(self.global.graph_nodes().borrow().values(), backend)
    }

    /// Store what livemix wants of the clock. Storing is not applying: what
    /// reaches the graph is the force below, or enforcement.
    fn store_graph(&mut self, ctx: &Context<Self>, next: GraphConfig) -> bool {
        if next == ctx.props().graph {
            return false;
        }

        let Some(payload) = next.encode() else {
            return false;
        };

        self.global
            .set_config(GraphConfig::KEY, payload, GraphConfig::SCOPE);

        false
    }
}

/// What the page is waiting for, once a restart has been asked for.
///
/// Two answers rather than a flag, because the page has two different things to
/// say: one of them is a link somebody may want to press early, and the other is
/// an explanation of why there is no link.
enum Restarting {
    /// livemix is expected back at this origin, and this page goes there as soon
    /// as it answers.
    Following(String),
    /// Where it comes back cannot be worked out from here, so nothing is
    /// watching for it.
    Lost,
}

/// What pressing Fixed starts from when no port has been chosen.
///
/// livemix's old default, which is as good a number as any and is the one an
/// older bookmark or a script written against it still holds.
const SUGGESTED_PORT: u16 = 8140;

/// Whether a host stands for "every interface" rather than for one of them.
///
/// Not somewhere a browser can be sent, which is the only reason the page has to
/// tell them apart.
fn is_wildcard(host: &str) -> bool {
    host == api::Bind::ANY || host == "::"
}

/// The bottom of the dim slider, and the point at which it means silence rather
/// than a level.
///
/// [`SoloConfig::MIN_DIM_DB`] is where the stored setting bottoms out, and it is
/// far below anything anybody dials in by ear: giving a slider the whole of that
/// range would spend most of its travel on cuts that all sound identical. So the
/// last step stands for "all the way down" and the rest is the range that can
/// actually be heard.
const DIM_FLOOR_DB: i32 = -60;

/// The stored dim as a position on the slider.
fn dim_to_knob(db: f32) -> i32 {
    if db <= DIM_FLOOR_DB as f32 {
        return DIM_FLOOR_DB;
    }

    (db.round() as i32).clamp(DIM_FLOOR_DB, SoloConfig::MAX_DIM_DB as i32)
}

/// A position on the slider as the dim to store. The bottom of the travel is
/// silence, which is [`SoloConfig::MIN_DIM_DB`] rather than the -60 dB it is
/// drawn at; see [`DIM_FLOOR_DB`].
fn dim_from_knob(knob: i32) -> f32 {
    if knob <= DIM_FLOOR_DB {
        return SoloConfig::MIN_DIM_DB;
    }

    (knob as f32).clamp(SoloConfig::MIN_DIM_DB, SoloConfig::MAX_DIM_DB)
}

/// A slider in whole decibels, reading out what it is set to.
///
/// `floor_is_silence` marks the sliders whose bottom step is not a level at all
/// but "all the way down", which is written as the -∞ every other decibel
/// readout in the application uses for it.
fn db_range(
    test: &'static str,
    min: i32,
    max: i32,
    value: i32,
    floor_is_silence: bool,
    on_change: Callback<i32>,
) -> Html {
    let oninput = on_change.reform(move |e: InputEvent| {
        let input: HtmlInputElement = e.target_unchecked_into();
        str::parse::<i32>(&input.value()).unwrap_or(0)
    });

    let label = if floor_is_silence && value <= min {
        "-∞ dB".to_owned()
    } else {
        format!("{value} dB")
    };

    html! {
        <div class="form-range">
            <input
                class="form-range-input"
                type="range"
                data-test={test}
                min={min.to_string()}
                max={max.to_string()}
                value={value.to_string()}
                {oninput} />
            <span class="form-range-value">{label}</span>
        </div>
    }
}

/// What a mode is called on the page.
fn mode_label(mode: SoloMode) -> &'static str {
    match mode {
        SoloMode::Auto => "solo-mode-auto",
        SoloMode::Cue => "solo-mode-cue",
        SoloMode::InPlace => "solo-mode-in-place",
    }
}

/// The answers of a setting whose names are *values*: a number with a unit on
/// it, which is the same in every language livemix is read in — exactly as a
/// plugin parameter's reading is.
///
/// A free function rather than a method beside [`Settings::named`], because
/// there is no language to resolve these against and so nothing to ask of
/// `self`.
fn valued<T, const N: usize>(all: [T; N], label: impl Fn(T) -> &'static str) -> Vec<Choice<T>>
where
    T: Copy,
{
    all.into_iter()
        .map(|value| Choice::new(value, label(value)))
        .collect()
}

/// What a resolved mode is called, for saying which one `Auto` settled on.
fn routing_label(routing: SoloRouting) -> &'static str {
    match routing {
        SoloRouting::Cue => "solo-mode-cue",
        SoloRouting::InPlace => "solo-mode-in-place",
    }
}

/// Every device livemix could open, as the buffer-size picker lists them: the
/// name it is published under, and what a person calls it.
///
/// **Only the running backend's**, because only those are devices livemix opens.
/// The graph model holds every node livemix can *see* — under PipeWire that is
/// every application on the machine with a port — and none of the rest has a
/// buffer size that is livemix's to set. Matched on the backend rather than on
/// `media.class`, since the question is who opens the device and not what kind
/// of thing it is.
///
/// Sorted by what is read rather than by the identifier, which on Windows is a
/// GUID and orders by nothing anybody can see. Ties broken by the identifier, so
/// two devices with one name still come out in a stable order rather than
/// swapping places between renders.
fn devices_of<'a>(
    nodes: impl Iterator<Item = &'a api::GraphNode>,
    backend: Option<api::AudioBackendKind>,
) -> Vec<Device> {
    let mut devices = nodes
        .filter(|node| node.backend_kind() == backend)
        .filter_map(|node| {
            Some(Device {
                name: node.name()?.to_owned(),
                label: node.label(),
                role: node.role(),
                periods: node.periods(),
                running: node.running_period(),
                buffer: node.buffer_frames(),
                rate: node.rate(),
                channels: node.channels(),
            })
        })
        .collect::<Vec<_>>();

    devices.sort_by(|a, b| a.label.cmp(&b.label).then_with(|| a.name.cmp(&b.name)));
    devices
}

/// One MIDI device the graph is offering, as the settings page lists it.
struct MidiOffer {
    /// What to call it.
    label: String,
    /// The rule that names it, which is what the Add press stores. `None` for
    /// something the graph gives nothing stable to write a rule against, which
    /// is offered unpressable rather than left out: what is on the machine is
    /// what the list is for.
    rule: Option<api::Rule>,
    /// Each port this offer stands for, as its own properties over its node's —
    /// which is what a rule is matched against, here and in the backend that
    /// resolves one (`audio::control::matching_ports`).
    ports: Vec<api::Props>,
}

impl MidiOffer {
    /// Whether a stored device's rule names this one.
    ///
    /// Any port of it, because a rule is written against a *port* and a device
    /// is several: one naming what a surface listens on has still named the
    /// device, and one naming the node has named all of them.
    fn matched(&self, rule: &api::Rule) -> bool {
        self.ports.iter().any(|props| rule.is_match(props))
    }
}

/// Every MIDI device the graph is offering.
///
/// **A node is a device, unless the node is a bridge carrying several.** That
/// exception is not exotic: it is how every ALSA MIDI device on a Linux machine
/// arrives. PipeWire's sequencer bridge publishes *one* node, `Midi-Bridge`,
/// and puts every keyboard, every control surface and the MIDI socket on the
/// audio interface on it as port pairs — so a list built by node offered a
/// single row called `Midi-Bridge`, standing for all of them at once, and no
/// device on the machine could be named. A rule stored from that row matches
/// every keyboard plugged in, which is not what anybody pressing it meant.
///
/// What says which ports are one device is `port.group`, which is PipeWire's
/// own answer to exactly that question — one value per sequencer client — and
/// a node whose MIDI ports carry one group (or none) is the ordinary case and
/// is still offered whole. A device is split out only where the graph has said
/// there is more than one.
///
/// **The group is what it is grouped by and not what it is named by.** A
/// group is `client_28`, an ALSA sequencer client number that is drawn again on
/// the next plug, so a rule holding one names a different device after a
/// reboot. `port.alias` is what survives, so that is what the rule enumerates —
/// one alias per endpoint the device presents, both directions of each, since a
/// capture port and the playback port beside it carry the same alias and a
/// surface with motors on it is reached through the second.
fn midi_offers<'a>(
    nodes: impl Iterator<Item = &'a api::GraphNode>,
    ports: impl Iterator<Item = &'a api::GraphPort>,
) -> Vec<MidiOffer> {
    let ports = ports.filter(|port| port.is_midi()).collect::<Vec<_>>();
    let mut out = Vec::new();

    for node in nodes {
        // In the order they were handed over, which is what the groups below
        // come out in and so what a device's aliases are enumerated in.
        let mine = ports
            .iter()
            .copied()
            .filter(|port| port.node == node.id)
            .collect::<Vec<_>>();

        if mine.is_empty() {
            continue;
        }

        let mut groups = Vec::new();

        for port in &mine {
            let group = port.props.get("port.group");

            if !groups.contains(&group) {
                groups.push(group);
            }
        }

        let name = node.name();

        // One group, or a graph that says nothing about groups at all: the node
        // is the device, which is every ordinary case — an application, a synth,
        // a keyboard that publishes a node of its own.
        if groups.len() < 2 {
            out.push(MidiOffer {
                label: node.label(),
                // Exactly what the node calls itself. A rule that *matched* on a
                // prefix would be livemix guessing which part of a name is the
                // device and which part is the session — and the rules window is
                // where somebody who knows the answer widens it.
                rule: name.map(|name| api::Rule::equals("node.name", name)),
                ports: mine.iter().map(|port| merged(node, port)).collect(),
            });

            continue;
        }

        for group in groups {
            let members = mine
                .iter()
                .copied()
                .filter(|port| port.props.get("port.group") == group)
                .collect::<Vec<_>>();

            let mut aliases = Vec::new();

            for port in &members {
                if let Some(alias) = port.props.get("port.alias")
                    && !aliases.contains(&alias)
                {
                    aliases.push(alias);
                }
            }

            // A group whose ports say nothing about themselves is one no rule
            // can name — the node's name catches every other group on the
            // bridge with it, which is the fault this whole function is about.
            let rule = match (name, aliases.is_empty()) {
                (Some(name), false) => Some(api::Rule::all([
                    api::Rule::equals("node.name", name),
                    api::Rule::any(
                        aliases
                            .iter()
                            .map(|alias| api::Rule::equals("port.alias", *alias)),
                    ),
                ])),
                _ => None,
            };

            out.push(MidiOffer {
                label: device_label(&aliases)
                    .or_else(|| members.first().map(|port| port.label()))
                    .unwrap_or_else(|| node.label()),
                rule,
                ports: members.iter().map(|port| merged(node, port)).collect(),
            });
        }
    }

    out.sort_by(|a, b| a.label.cmp(&b.label));
    out
}

/// What a bridged device is called: the half of `port.alias` before the colon,
/// where every alias of the device agrees on it.
///
/// That form is the sequencer bridge's own (`<client>:<port>`, so
/// `Minilab3:Minilab3 MIDI`), and the client half is the only place the name of
/// a bridged device is written down at all — the node is called `Midi-Bridge`
/// and the port name has the endpoint and the direction on it. Where the
/// aliases disagree, or carry no colon, this answers nothing rather than
/// guessing, and the caller falls back to what a port calls itself.
fn device_label(aliases: &[&str]) -> Option<String> {
    let mut named: Option<&str> = None;

    for alias in aliases {
        let (client, _) = alias.split_once(':')?;

        if client.is_empty() || *named.get_or_insert(client) != client {
            return None;
        }
    }

    named.map(str::to_owned)
}

/// One port's properties over its node's, owned, which is what a rule is
/// matched against. [`api::GraphPort::matched`] is the same union borrowed, and
/// the port's own win there for the reason they win here.
fn merged(node: &api::GraphNode, port: &api::GraphPort) -> api::Props {
    let mut props = node.props.clone();

    for (key, value) in &port.props {
        props.insert(key.clone(), value.clone());
    }

    props
}

/// What a device's row has to say about running at something other than the
/// size asked of it, as the message to say it with.
///
/// **Rounding is claimed only where rounding is the explanation.** The page used
/// to say "this device counts in multiples of 32, so a size that is not one is
/// rounded down" about *any* disagreement — which put that sentence under 288
/// frames on a device counting in 32s, where 288 is exactly a multiple of 32 and
/// nothing was rounded at all. The size a device would be given is
/// [`api::graph::Periods::fit`] and nothing else, so that is what decides: it
/// answering `running` is a rounding, and it answering anything else is a device
/// that was not given what it was asked for, which is a different sentence with
/// a different remedy.
///
/// **And a size outside the range says nothing here**, because
/// `device_out_of_range` above has already said it — including what livemix does
/// about it, which is the same thing this would be explaining a second time.
///
/// `None` is a device with nothing to report: running at what it was asked for,
/// or not open, which is `clock-device-running`'s row rather than a warning.
fn device_running_hint(
    wanted: u32,
    running: u32,
    reports: Option<api::graph::Periods>,
) -> Option<&'static str> {
    if running == wanted {
        return None;
    }

    if let Some(periods) = reports {
        if !(periods.min..=periods.max).contains(&wanted) {
            return None;
        }

        if periods.fit(wanted) == running {
            return Some("clock-rounded");
        }
    }

    // Reachable, and not reached. Ordinarily somebody else got to the device
    // first: Windows lets the shared engine's period be moved only while nothing
    // else is using it.
    Some("clock-device-refused")
}

/// One device the picker offers.
///
/// **The direction is carried because the label alone does not tell two devices
/// apart.** A sound card is published as a render endpoint and a capture
/// endpoint, and Windows gives both the same friendly name — so a list built
/// from descriptions has `Line 1 (Virtual Audio Cable)` twice, and nothing on
/// screen says which of them a size would be set on. Found by looking, on a
/// machine with four virtual cables on it.
///
/// **Everything the page says about a device is carried here**, rather than the
/// picker taking the name and each reading going back to the graph for the rest.
/// One walk of the nodes is what makes the row in the list and the rows under it
/// the same device's answers — and the list is built on every render anyway, so
/// the readings ride along for nothing.
struct Device {
    /// The name it is published under, which is what a stored size is keyed by.
    name: String,
    /// What a person calls it.
    label: String,
    /// What it is — played into, or read from — or `None` for a node that did
    /// not say.
    role: Option<api::Role>,
    /// What it says it will run at: its default, its range and the unit it
    /// counts in. **This device's own**, asked of it by name — the range on
    /// screen used to be whichever endpoint the cycle was paced by, printed
    /// against every device in the list.
    ///
    /// `None` for a machine too old to be asked ([`IAudioClient3`] arrived in
    /// Windows 10 1703) or a device that answered with nothing usable, which is
    /// also what makes its size unsettable: there is nothing to ask it for.
    ///
    /// [`IAudioClient3`]: https://learn.microsoft.com/en-us/windows/win32/api/audioclient/nn-audioclient-iaudioclient3
    periods: Option<api::graph::Periods>,
    /// What livemix actually opened it at, where it has it open. Absent means
    /// nothing is patched through it — see [`api::graph::period::RUNNING`].
    running: Option<u32>,
    /// How many frames the buffer livemix reads or writes on it holds, where it
    /// has it open — see [`api::graph::period::BUFFER`].
    ///
    /// **Not the period beside it.** The period is how often the device wakes
    /// livemix; this is the buffer that wake is served out of, and it is the
    /// number somebody setting a buffer size is looking for.
    buffer: Option<u32>,
    /// The rate its own engine is mixing at, which is not the desk's: a
    /// microphone at 44.1k beside speakers at 48k is the ordinary shape of a
    /// laptop, and livemix asks the engine to convert between them.
    rate: Option<u32>,
    /// How many channels it carries.
    channels: Option<u32>,
}

/// Whether the clock page's two remedies are live: holding the size against
/// whatever else moves it, and writing it to the clock now.
///
/// **A rule about answers rather than about a page**, so it can be checked
/// without a browser — which matters more here than anywhere else on this page:
/// the browser suite runs with no audio thread at all, so no test it could
/// contain would ever see a backend report itself, and this is the only place
/// the PipeWire answer is actually asserted.
///
/// Both remedies exist for one problem — a size every client on the machine
/// shares, which any of them can move — so both are dead where livemix opens its
/// own devices and the size it opened them at is the size. That is not the same
/// as the size being unsettable: it is still stored, still picked, and still what
/// the devices are reopened at. See [`api::QuantumControl`].
///
/// `at_wanted` is the clock already being where it is wanted, which is nothing to
/// write rather than something refused.
fn remedies(control: api::QuantumControl, writable: bool, at_wanted: bool) -> (bool, bool) {
    let shared = control.is_shared();

    (shared, shared && writable && !at_wanted)
}

#[cfg(test)]
mod tests {
    use super::{
        Settings, SettingsTab, device_label, device_running_hint, devices_of, midi_offers, remedies,
    };

    /// A node as a backend publishes one: the name a link is written against,
    /// what a person reads, which way audio goes through it, and which backend
    /// it came out of.
    fn node(
        at: u32,
        name: &str,
        label: &str,
        class: &str,
        backend: api::AudioBackendKind,
    ) -> api::GraphNode {
        api::GraphNode {
            id: api::GlobalId::new(at),
            props: [
                ("node.name", name),
                ("node.description", label),
                ("media.class", class),
                (api::graph::BACKEND, backend.name()),
            ]
            .into_iter()
            .collect(),
        }
    }

    /// The same node with what the endpoint answered when it was asked: its
    /// engine rate, the periods it will take, and what livemix has it open at.
    ///
    /// `granted` is a stream's two numbers — the period it was opened at and the
    /// buffer that period is served out of — which the backend stamps together
    /// or not at all.
    fn reporting(
        mut node: api::GraphNode,
        rate: u32,
        periods: api::graph::Periods,
        granted: Option<(u32, u32)>,
    ) -> api::GraphNode {
        node.props.insert("audio.rate", rate.to_string());
        node.props.insert("audio.channels", "2");
        node.props
            .insert(api::graph::period::DEFAULT, periods.default.to_string());
        node.props.insert(
            api::graph::period::FUNDAMENTAL,
            periods.fundamental.to_string(),
        );
        node.props
            .insert(api::graph::period::MIN, periods.min.to_string());
        node.props
            .insert(api::graph::period::MAX, periods.max.to_string());

        if let Some((running, buffer)) = granted {
            node.props
                .insert(api::graph::period::RUNNING, running.to_string());
            node.props
                .insert(api::graph::period::BUFFER, buffer.to_string());
        }

        node
    }

    /// **Every device answers for itself, and the page reads each device's own
    /// answer.**
    ///
    /// This is the whole of what the section replaced. The range, the default and
    /// the unit used to be published off *one* endpoint — whichever the cycle
    /// happened to be paced by, picked without anybody being asked — and printed
    /// as the machine's, so a laptop's built-in microphone and the interface
    /// plugged into it were shown the same numbers and only one of them was
    /// telling the truth. Two devices that genuinely differ is the ordinary case,
    /// not the exotic one.
    #[test]
    fn each_devices_range_is_the_range_that_device_reported() {
        let mic = api::graph::Periods {
            default: 480,
            fundamental: 480,
            min: 480,
            max: 1440,
        };

        let interface = api::graph::Periods {
            default: 480,
            fundamental: 16,
            min: 144,
            max: 2048,
        };

        let nodes = [
            reporting(
                node(
                    1,
                    "{mic-guid}",
                    "Microphone",
                    "Audio/Source",
                    api::AudioBackendKind::Wasapi,
                ),
                44_100,
                mic,
                None,
            ),
            reporting(
                node(
                    2,
                    "{interface-guid}",
                    "Scarlett 2i2",
                    "Audio/Sink",
                    api::AudioBackendKind::Wasapi,
                ),
                48_000,
                interface,
                Some((144, 432)),
            ),
        ];

        let listed = devices_of(nodes.iter(), Some(api::AudioBackendKind::Wasapi));

        let read = |name: &str| {
            listed
                .iter()
                .find(|device| device.name == name)
                .expect("a device the picker listed")
        };

        let (mic_row, interface_row) = (read("{mic-guid}"), read("{interface-guid}"));

        assert_eq!(mic_row.periods, Some(mic));
        assert_eq!(interface_row.periods, Some(interface));

        // The rate too, which is the desk's on neither of them: livemix asks the
        // engine to convert, so a device's own rate is a fact about the device.
        assert_eq!(mic_row.rate, Some(44_100));
        assert_eq!(interface_row.rate, Some(48_000));

        // **And what is open is not what is merely reported.** The interface has
        // a stream on it and the microphone has not, which is a different row on
        // the page and must not be answered with the device's default.
        assert_eq!(interface_row.running, Some(144));
        assert_eq!(mic_row.running, None);

        // **The buffer that period is served out of, which is its own number.**
        // A device is woken every 144 frames and holds three of them, and "the
        // buffer this device is using" means the second of those — so the page
        // reads it rather than printing the period twice.
        assert_eq!(interface_row.buffer, Some(432));
        assert_eq!(mic_row.buffer, None);
    }

    /// **A device that will not say is a device with no answer, not a device
    /// with somebody else's.** A machine older than `IAudioClient3` reports no
    /// periods at all, and the readings then have to come out blank rather than
    /// falling back to whatever the last device that *did* answer said.
    #[test]
    fn a_device_that_reported_nothing_reports_nothing() {
        let nodes = [node(
            1,
            "{guid}",
            "Line In",
            "Audio/Source",
            api::AudioBackendKind::Wasapi,
        )];

        let listed = devices_of(nodes.iter(), Some(api::AudioBackendKind::Wasapi));

        assert_eq!(listed[0].periods, None);
        assert_eq!(listed[0].running, None);
        assert_eq!(listed[0].buffer, None);
        assert_eq!(listed[0].rate, None);
        assert_eq!(listed[0].channels, None);
    }

    /// **The picker lists the devices livemix opens, and nothing else.** The
    /// graph model holds every node livemix can see — under PipeWire that is
    /// every application on the machine with a port — and a buffer size is only
    /// livemix's to set on the ones it opens itself.
    #[test]
    fn only_the_running_backends_devices_can_be_configured() {
        let nodes = [
            node(
                1,
                "{guid-b}",
                "Speakers",
                "Audio/Sink",
                api::AudioBackendKind::Wasapi,
            ),
            node(
                2,
                "alsa_output.x",
                "Line out",
                "Audio/Sink",
                api::AudioBackendKind::PipeWire,
            ),
            node(
                3,
                "{guid-a}",
                "Line In",
                "Audio/Source",
                api::AudioBackendKind::Wasapi,
            ),
        ];

        let listed = devices_of(nodes.iter(), Some(api::AudioBackendKind::Wasapi));

        // Read in the order a person reads them, not by an identifier that on
        // Windows is a GUID.
        assert_eq!(
            listed.iter().map(|d| d.label.as_str()).collect::<Vec<_>>(),
            ["Line In", "Speakers"]
        );

        // And a backend that is not running has no devices to offer, which is
        // what the page draws its "nothing to configure" hint from.
        assert!(devices_of(nodes.iter(), None).is_empty());
    }

    /// **A sound card is two devices with one name, and the list has to tell
    /// them apart.** Found by opening the page on a machine with four virtual
    /// cables on it: every one of them was listed twice, identically, and
    /// nothing on screen said which of the two a size would be set on.
    ///
    /// The direction is what tells them apart, and it is inverted the way the
    /// whole graph model inverts it: a **sink** is something you play *into*, so
    /// it is the `Input` and the playback device.
    #[test]
    fn one_sound_card_is_two_devices_and_the_list_says_which() {
        let nodes = [
            node(
                1,
                "{render-guid}",
                "Line 1 (Virtual Audio Cable)",
                "Audio/Sink",
                api::AudioBackendKind::Wasapi,
            ),
            node(
                2,
                "{capture-guid}",
                "Line 1 (Virtual Audio Cable)",
                "Audio/Source",
                api::AudioBackendKind::Wasapi,
            ),
        ];

        let listed = devices_of(nodes.iter(), Some(api::AudioBackendKind::Wasapi));

        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0].label, listed[1].label, "one name, two devices");

        let roles = listed.iter().map(|d| d.role).collect::<Vec<_>>();

        assert!(
            roles.contains(&Some(api::Role::Sink)) && roles.contains(&Some(api::Role::Source)),
            "the two are not told apart: {roles:?}"
        );
    }

    /// **Two devices with one name still come out in a stable order.** A machine
    /// with a pair of identical interfaces is the ordinary case this is about,
    /// and a list that swapped them between renders would move the row under
    /// somebody's pointer.
    #[test]
    fn devices_sharing_a_name_are_still_ordered() {
        let nodes = [
            node(
                1,
                "{guid-b}",
                "Scarlett 2i2",
                "Audio/Sink",
                api::AudioBackendKind::Wasapi,
            ),
            node(
                2,
                "{guid-a}",
                "Scarlett 2i2",
                "Audio/Sink",
                api::AudioBackendKind::Wasapi,
            ),
        ];

        let listed = devices_of(nodes.iter(), Some(api::AudioBackendKind::Wasapi));

        assert_eq!(listed[0].name, "{guid-a}");
        assert_eq!(listed[1].name, "{guid-b}");
    }

    /// **What livemix ships expecting still works.** Every control on the clock
    /// page is there for a graph whose size other clients can move, and the
    /// capability rewrite that taught the page about backends which have no such
    /// graph is exactly the change that could have turned them all off for the
    /// one that does.
    #[test]
    fn a_graph_keeps_both_of_its_remedies() {
        let graph = api::AudioBackendKind::PipeWire.capabilities().quantum;

        assert_eq!(remedies(graph, true, false), (true, true));

        // Nothing to write is not a refusal: the switch stands, and the button
        // has no work to do until the wanted size moves off the one in force.
        assert_eq!(remedies(graph, true, true), (true, false));

        // The daemon's settings object is not bound. Worth waiting on, so the
        // switch stays: enforcement imposes the size if it ever becomes
        // writable.
        assert_eq!(remedies(graph, false, false), (true, false));
    }

    /// And a backend that opens its own devices has neither the problem nor the
    /// remedy, however writable the machine claims to be.
    #[test]
    fn a_backend_that_owns_its_devices_has_nothing_to_hold_or_apply() {
        for kind in [api::AudioBackendKind::Wasapi, api::AudioBackendKind::Null] {
            let control = kind.capabilities().quantum;

            for writable in [true, false] {
                assert_eq!(
                    remedies(control, writable, false),
                    (false, false),
                    "{kind} has no shared size to hold or apply"
                );
            }
        }
    }

    /// **The buffer section is named after what is running**, and all three
    /// namings have to be different or the enum buys nothing: a quantum the whole
    /// graph negotiates, a period per device livemix opens, and a clock with no
    /// device behind it are three different things to be reading about.
    #[test]
    fn the_buffer_section_is_named_by_its_backend() {
        let graph = Settings::section_title(api::QuantumControl::Negotiated);
        let device = Settings::section_title(api::QuantumControl::PerStream);
        let fixed = Settings::section_title(api::QuantumControl::Fixed);

        assert_ne!(graph, device);
        assert_ne!(device, fixed);
        assert_ne!(graph, fixed);
    }

    /// **And the tabs are not.** Naming the section is what the vocabulary is
    /// for; naming the *tab* after it made a rail that reshuffled its own words
    /// as a daemon came up, which is a page moving under the pointer of somebody
    /// on the way to it.
    #[test]
    fn every_tab_reads_the_same_whatever_is_running() {
        let labels = SettingsTab::ALL.map(SettingsTab::label);

        for (at, label) in labels.iter().enumerate() {
            assert!(
                !labels[at + 1..].contains(label),
                "{label} names two tabs, so one of them cannot be told from the other"
            );
        }

        // And the buffer section's own names are not among them: the section is
        // headed inside the page, and a heading that repeated the tab above it
        // would be the same word twice with a rule between.
        for control in [
            api::QuantumControl::Negotiated,
            api::QuantumControl::PerStream,
            api::QuantumControl::Fixed,
        ] {
            let section = Settings::section_title(control);

            assert!(
                !labels.contains(&section),
                "the {section} section is also a tab"
            );
        }
    }

    /// A device that counts in 32s over the range a laptop's built-in output
    /// reports, which is the shape the rounding hint was written for.
    fn counting_in(fundamental: u32) -> api::graph::Periods {
        api::graph::Periods {
            default: 480,
            fundamental,
            min: 128,
            max: 480,
        }
    }

    /// **A size on the unit was never rounded, so nothing may say it was.**
    /// Asking a device that counts in 32s for 288 frames and being told "this
    /// device counts in multiples of 32, so a size that is not one is rounded
    /// down" is the page explaining a rounding that did not happen — 288 is a
    /// multiple of 32, and it is exactly what the device would be given.
    ///
    /// What had gone wrong underneath was staleness: the reading was the period
    /// the device was running *before* the size was picked, and the page had
    /// nothing watching the graph to hear it move. That is fixed where the
    /// listener is; this is the half that stops the sentence being nonsense
    /// whenever the two numbers do disagree for some other reason.
    #[test]
    fn a_size_the_device_takes_is_never_reported_as_rounded() {
        let periods = counting_in(32);

        // Reachable and reached, which is the ordinary case and says nothing.
        assert_eq!(device_running_hint(288, 288, Some(periods)), None);

        // Reachable and not reached. Something else has the engine; that is what
        // is said, and not a rounding.
        assert_eq!(
            device_running_hint(288, 256, Some(periods)),
            Some("clock-device-refused")
        );
    }

    /// **And a size off the unit is a rounding, which is the sentence that
    /// helps.** The device would be given the multiple below, so the page says
    /// which one and why.
    #[test]
    fn a_size_off_the_unit_is_reported_as_the_rounding_it_is() {
        let periods = counting_in(128);

        assert_eq!(
            device_running_hint(288, 256, Some(periods)),
            Some("clock-rounded")
        );

        // The unit is the whole of the explanation, so a device that never said
        // what it counts in cannot be given it.
        assert_eq!(
            device_running_hint(288, 256, None),
            Some("clock-device-refused")
        );
    }

    /// **A size outside the range is said once**, by the row above this one,
    /// which also says what livemix does about it. Said twice it read as two
    /// faults, the second of them describing a rounding that is really a clamp.
    #[test]
    fn a_size_outside_the_range_is_left_to_the_row_that_says_so() {
        let periods = counting_in(32);

        assert_eq!(device_running_hint(4096, 480, Some(periods)), None);
        assert_eq!(device_running_hint(64, 128, Some(periods)), None);
    }

    /// One MIDI port as the sequencer bridge publishes it: what it carries,
    /// which client of the bridge it belongs to, and the two names it goes by.
    fn midi_port(
        at: u32,
        node: u32,
        direction: api::Direction,
        group: &str,
        name: &str,
        alias: &str,
    ) -> api::GraphPort {
        api::GraphPort {
            id: api::GlobalId::new(at),
            node: api::GlobalId::new(node),
            direction,
            props: [
                ("format.dsp", "8 bit raw midi"),
                ("port.group", group),
                ("port.name", name),
                ("port.alias", alias),
            ]
            .into_iter()
            .collect(),
        }
    }

    /// A bare node, for the graph shapes that are only about their ports.
    fn named(at: u32, name: &str) -> api::GraphNode {
        api::GraphNode {
            id: api::GlobalId::new(at),
            props: [("node.name", name)].into_iter().collect(),
        }
    }

    /// **Every ALSA MIDI device on a Linux machine arrives on one node.**
    ///
    /// This is `pw-dump` on the machine this was written against, cut down: a
    /// `Midi-Bridge` carrying a keyboard, an audio interface's MIDI socket and
    /// the kernel's own through-port, each a client of the bridge with a port
    /// each way. Listed by node it was one row called *Midi-Bridge*, which is
    /// not a device anybody has, and the rule it stored named all three at once.
    #[test]
    fn a_bridge_offers_each_device_on_it_and_not_itself() {
        let nodes = [named(51, "Midi-Bridge")];

        let ports = [
            midi_port(
                52,
                51,
                api::Direction::Input,
                "client_14",
                "Midi Through: Port-0 (playback)",
                "Midi Through:Midi Through Port-0",
            ),
            midi_port(
                54,
                51,
                api::Direction::Output,
                "client_14",
                "Midi Through: Port-0 (capture)",
                "Midi Through:Midi Through Port-0",
            ),
            midi_port(
                235,
                51,
                api::Direction::Input,
                "client_28",
                "Minilab3: MIDI (playback)",
                "Minilab3:Minilab3 MIDI",
            ),
            midi_port(
                154,
                51,
                api::Direction::Output,
                "client_28",
                "Minilab3: MIDI (capture)",
                "Minilab3:Minilab3 MIDI",
            ),
            midi_port(
                173,
                51,
                api::Direction::Input,
                "client_28",
                "Minilab3: MCU/HUI (playback)",
                "Minilab3:Minilab3 MCU/HUI",
            ),
            midi_port(
                279,
                51,
                api::Direction::Output,
                "client_28",
                "Minilab3: MCU/HUI (capture)",
                "Minilab3:Minilab3 MCU/HUI",
            ),
        ];

        let offers = midi_offers(nodes.iter(), ports.iter());

        let labels = offers
            .iter()
            .map(|offer| offer.label.as_str())
            .collect::<Vec<_>>();

        assert_eq!(labels, ["Midi Through", "Minilab3"]);

        let minilab = &offers[1];

        // Both endpoints and both directions of each, since a rule is what the
        // ear is linked by and a surface with motors on it is written to.
        assert_eq!(minilab.ports.len(), 4);

        // Named by what survives the next plug. `port.group` is the sequencer
        // client number and is not it.
        assert_eq!(
            minilab.rule.as_ref().map(ToString::to_string).as_deref(),
            Some(
                "node.name = \"Midi-Bridge\" and \
                 (port.alias = \"Minilab3:Minilab3 MIDI\" \
                 or port.alias = \"Minilab3:Minilab3 MCU/HUI\")"
            )
        );

        // And that rule names this device and no other on the bridge.
        let rule = minilab.rule.clone().unwrap();
        assert!(minilab.matched(&rule));
        assert!(!offers[0].matched(&rule));
    }

    /// **A node carrying one device is still that device**, which is every
    /// other MIDI node there is: an application, a synth, a BLE server whose
    /// two ports are one thing. Splitting on `port.alias` alone would have made
    /// this two devices, each reachable in one direction.
    #[test]
    fn a_node_carrying_one_device_is_offered_whole() {
        let nodes = [named(56, "bluez_midi.server")];

        let ports = [
            midi_port(57, 56, api::Direction::Input, "group.0", "in", "in"),
            midi_port(58, 56, api::Direction::Output, "group.0", "out", "out"),
        ];

        let offers = midi_offers(nodes.iter(), ports.iter());

        assert_eq!(offers.len(), 1);
        assert_eq!(offers[0].label, "bluez_midi.server");
        assert_eq!(offers[0].ports.len(), 2);

        assert_eq!(
            offers[0].rule.as_ref().map(ToString::to_string).as_deref(),
            Some("node.name = \"bluez_midi.server\"")
        );
    }

    /// A node with nothing but audio on it is not a MIDI device, and a node
    /// with no ports at all is nothing to offer.
    #[test]
    fn only_a_node_with_a_midi_port_is_offered() {
        let nodes = [named(1, "an-interface"), named(2, "a-silent-thing")];

        let ports = [api::GraphPort {
            id: api::GlobalId::new(3),
            node: api::GlobalId::new(1),
            direction: api::Direction::Output,
            props: [
                ("format.dsp", "32 bit float mono audio"),
                ("port.name", "capture_FL"),
            ]
            .into_iter()
            .collect(),
        }];

        assert!(midi_offers(nodes.iter(), ports.iter()).is_empty());
    }

    /// The client half of `port.alias` is the only place a bridged device's
    /// name is written down — and it is read only where every endpoint of the
    /// device agrees on it, since a disagreement means the form is not the one
    /// this is reading.
    #[test]
    fn a_bridged_device_is_named_by_what_its_aliases_agree_on() {
        assert_eq!(
            device_label(&["Minilab3:Minilab3 MIDI", "Minilab3:Minilab3 ALV"]),
            Some("Minilab3".to_owned())
        );

        assert_eq!(
            device_label(&["AG06/AG03:AG06/AG03 MIDI 1"]),
            Some("AG06/AG03".to_owned())
        );

        assert_eq!(device_label(&["in", "out"]), None);
        assert_eq!(device_label(&["a:one", "b:two"]), None);
        assert_eq!(device_label(&[":one"]), None);
        assert_eq!(device_label(&[]), None);
    }
}

/// The l10n key naming where a link stands. A `match` rather than a formatted
/// key, so a state added later is a compile error here rather than a missing
/// string — and there is one set of words for it, which is the whole point of
/// there being one state.
fn peer_state_key(state: api::PeerState) -> &'static str {
    match state {
        api::PeerState::Connecting => "peer-connecting",
        api::PeerState::Connected => "peer-connected",
        api::PeerState::Down => "peer-down",
        api::PeerState::Refused => "peer-refused",
    }
}
