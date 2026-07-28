use std::collections::BTreeMap;
use std::rc::Rc;

use api::{
    BusId, ChainHost, ChannelMap, ControlTarget, DcaId, Direction, Insertion, Kind, PluginId,
    PluginKind, PortId, Transfer,
};
use musli_web::web03::prelude::*;
use wasm_bindgen::UnwrapThrowExt;
use web_sys::HtmlInputElement;
use yew::prelude::*;
use yew::virtual_dom::VList;

use crate::Global;
use crate::components::mix_view::{PAGE_ALL, PAGE_SIZES};
use crate::components::{
    ChainSlot, ConfigTarget, Group, MixConfig, MixView, MixViewId, Reorder, SampleSource, Strip,
    StripKey,
};
use crate::l10n::{L10n, args};
use crate::state::{Change, Listener};
use crate::ui::{Carried, GraphFilter, OpenWindows, RoutingFilter, WindowId};

/// What an empty slot at the end of a run of strips adds when pressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Add {
    Port(Direction),
    Bus,
    Dca,
}

/// What the inputs section has been given over to, when it has been.
///
/// Both are the same gesture — a strip asking "what feeds me?" and getting the
/// answer where the inputs were — and they differ only in what the button on
/// each strip does when pressed: a bus makes a route, a DCA takes the strip
/// under it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Feeding {
    Bus(BusId),
    Dca(DcaId),
}

/// What a drag is currently over, and so what a release would mean.
///
/// A strip is a place to land *beside*; a page is a place to land at the *end*
/// of. One field rather than one per kind of target, because a drag is over
/// exactly one thing and two fields would have to be kept from both being set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Over {
    Strip(StripKey),
    Page(Group, usize),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct MixPortState {
    pub(crate) gain: f32,
    pub(crate) mute: bool,
    pub(crate) solo: bool,
}

pub(crate) enum Msg {
    /// Something the mixer draws moved. Which one is not worth distinguishing
    /// here: every strip is rebuilt from the model on each render anyway.
    Redraw,
    SetOpenWindows(OpenWindows),
    SetMixView(MixView),
    SetL10n(L10n),
    /// Open a host's plugin window, or close it if it is already open, working
    /// on one of its effects if the press named one.
    TogglePlugins(ChainHost, Option<PluginId>),
    /// Engage or bypass one effect from the strip it sits on.
    SetPluginEnabled(ChainHost, PluginId, bool),
    /// An effect was dropped into a strip's rail: what was carried and where
    /// from, the strip it landed on, the gap within it, and whether it moves or
    /// is copied. One message for every drop, because a drop is one gesture —
    /// the source and destination being the same strip is not a different kind
    /// of edit, it is the same edit with the same two ends.
    PlacePlugin(Carried, ChainHost, Insertion, u32, Transfer),
    /// Put an effect into one of a strip's own chain gaps, picked from the rail.
    AddPlugin(ChainHost, PluginKind, Insertion, u32),
    /// Show or hide the sources feeding one bus.
    ToggleBusInputs(BusId),
    /// Show or hide the strips one DCA is riding.
    ToggleDcaTargets(DcaId),
    /// Turn one group to another page of its strips.
    SetPage(Group, usize),
    /// Change this view's own arrangement: which groups it shows, how many at a
    /// time, what it is called, and which strips it hides.
    SetConfig(MixConfig),
    /// Show or hide one strip in this view.
    SetStripShown(StripKey, bool),
    /// Route an input into the bus whose sends are on show, or unroute it.
    SetSendRouted(BusId, PortId, bool),
    /// Put a strip under the DCA whose assignments are on show, or take it out.
    SetDcaRides(DcaId, api::DcaTarget, bool),
    UpdateState(ControlTarget, MixPortState),
    SetPortTrim(PortId, f32),
    /// Invert or restore one of an input port's channels.
    SetPortPolarity(PortId, usize, bool),
    SetPortBalance(PortId, f32),
    SetBusBalance(BusId, f32),
    SetBusInputBalance(BusId, PortId, f32),
    SetPortAnalyze(PortId, bool),
    SetBusAnalyze(BusId, bool),
    SetBusInputAnalyze(BusId, PortId, bool),
    /// Move where a strip's meter and analyzer read, from the strip itself
    /// rather than from its edit window.
    SetPortMeter(PortId, Insertion),
    SetBusMeter(BusId, Insertion),
    SetBusInputMeter(BusId, PortId, Insertion),
    OpenConfig(ConfigTarget),
    /// Show where a strip is wired: a port's own patchbay, a bus's routes.
    OpenRoutes(WindowId),
    /// Take a strip off the surface. The strip has already asked whether to.
    RemovePort(Direction, PortId),
    RemoveBus(BusId),
    RemoveDca(DcaId),
    /// Add a port to one side of the surface, with a default configuration.
    AddPort(Direction),
    /// Add a bus, with a default configuration.
    AddBus,
    /// Add a DCA. It carries no signal, so there is no layout to choose.
    AddDca,
    /// A strip was picked up, hovered over, released, or let go of.
    DragStart(StripKey),
    DragOver(StripKey),
    Drop(StripKey),
    DragEnd,
    /// A strip was carried over one of a group's pages, off it again, or
    /// released on it — which sends it to the end of that page.
    DragOverPage(Group, usize),
    DragLeavePage(Group, usize),
    DropOnPage(Group, usize),
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    /// Which mixer this is. Part of the window's identity, so two mixers are two
    /// windows with two arrangements.
    pub(crate) view: MixViewId,
    pub(crate) ready: bool,
    #[prop_or_default]
    pub(crate) bus: Option<BusId>,
    pub(crate) onwebsocketerror: Callback<ws::Error>,
}

pub(crate) struct Mix {
    global: Global,
    _global_handle: ContextHandle<Global>,
    /// What this component is watching. Held because dropping a listener is how
    /// you stop watching.
    _ports: Listener<Change<PortId>>,
    _order: Listener<()>,
    _buses: Listener<Change<BusId>>,
    _dcas: Listener<Change<DcaId>>,
    _plugins: Listener<Change<ChainHost>>,
    open_windows: OpenWindows,
    _open_windows_handle: ContextHandle<OpenWindows>,
    /// What every mixer shows, and which of them are unlocked. Owned above the
    /// mixer because what it shows is persisted: the surface comes back the way
    /// it was left. Both are asked by `ctx.props().view` — this component is one
    /// mixer, and neither answer is the same for the tab beside it.
    view: MixView,
    _view_handle: ContextHandle<MixView>,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
    /// Whose sends are occupying the inputs section, if any.
    ///
    /// One bus at a time, and in the place the input strips would be rather than
    /// beside the bus: this is a console's "send to fader", where pressing a bus
    /// puts what each input is sending to it under the same hands that were on
    /// the inputs a moment ago. Two at once would be two answers to "what am I
    /// sending", and neither would be where the inputs were.
    sends: Option<Feeding>,
    /// Which page each group is turned to. Not remembered anywhere: a page is
    /// where you happen to be looking, not a setting.
    pages: BTreeMap<Group, usize>,
    /// The strip being dragged, and what it is currently over. A drop moves the
    /// first to where the second stands.
    drag: Option<StripKey>,
    over: Option<Over>,
}

impl Component for Mix {
    type Message = Msg;
    type Properties = Props;

    #[inline]
    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = ctx
            .link()
            .context::<Global>(Callback::noop())
            .expect_throw("missing global");

        // The mixer draws strips, so it watches the strips: a port or a bus
        // moving, them being reordered, and the chains whose enabled count each
        // strip shows. Nothing else in the model redraws it — a timings tick, a
        // graph link, another session being renamed all used to.
        let link = ctx.link();

        let _ports = global.on_ports(link.callback(|_| Msg::Redraw));
        let _order = global.on_order(link.callback(|()| Msg::Redraw));
        let _buses = global.on_buses(link.callback(|_| Msg::Redraw));
        let _dcas = global.on_dcas(link.callback(|_| Msg::Redraw));
        let _plugins = global.on_plugins(link.callback(|_| Msg::Redraw));

        let (open_windows, _open_windows_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetOpenWindows))
            .expect_throw("missing open windows");

        let (view, _view_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetMixView))
            .expect_throw("missing mix view");

        let (l10n, _l10n_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetL10n))
            .expect_throw("missing l10n");

        Self {
            global,
            _global_handle,
            _ports,
            _order,
            _buses,
            _dcas,
            _plugins,
            open_windows,
            _open_windows_handle,
            view,
            _view_handle,
            l10n,
            _l10n_handle,
            // A `/mix/:bus_id` link opens with that bus's routes already shown,
            // which is the only thing naming a bus in the URL can usefully mean.
            sends: ctx.props().bus.map(Feeding::Bus),
            pages: BTreeMap::new(),
            drag: None,
            over: None,
        }
    }

    #[inline]
    fn changed(&mut self, ctx: &Context<Self>, old: &Self::Properties) -> bool {
        if ctx.props().bus != old.bus
            && let Some(bus) = ctx.props().bus
        {
            self.sends = Some(Feeding::Bus(bus));
        }

        // Destructured rather than listed, for the reason in "Changing
        // something from the browser": a prop added later and left off a list
        // is a surface that goes on drawing what it had. Nothing here is a
        // callback, so all of it counts.
        let Props {
            view,
            ready,
            bus,
            onwebsocketerror: _,
        } = ctx.props();

        *view != old.view || *ready != old.ready || *bus != old.bus
    }

    #[inline]
    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::Redraw => true,
            Msg::SetOpenWindows(open_windows) => {
                self.open_windows = open_windows;
                true
            }
            Msg::SetMixView(view) => {
                // Every group starts again from the top when the page size
                // changes: the strip that was in front of you is on a different
                // page now, and there is no sensible page to be on if it is not
                // the first. Hiding a group is not that — the strips have not
                // moved, only the groups around them — so it leaves the pages
                // alone.
                if view.config(ctx.props().view).page_size
                    != self.view.config(ctx.props().view).page_size
                {
                    self.pages.clear();
                }

                self.view = view;
                true
            }
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
            Msg::TogglePlugins(host, focus) => {
                match focus {
                    Some(plugin_id) => self.open_windows.open_at(host, plugin_id),
                    None => self.open_windows.toggle(host),
                }

                false
            }
            Msg::SetPluginEnabled(host, plugin_id, enabled) => {
                self.global.set_plugin_enabled(host, plugin_id, enabled);
                false
            }
            Msg::PlacePlugin(carried, to, insertion, position, transfer) => {
                self.global.place_plugin(
                    carried.from,
                    carried.plugin_id,
                    to,
                    insertion,
                    position,
                    transfer,
                );
                false
            }
            Msg::AddPlugin(host, kind, insertion, position) => {
                self.global.add_plugin(host, kind, insertion, position);
                false
            }
            Msg::SetConfig(config) => {
                self.view.set_config(ctx.props().view, config);
                false
            }
            Msg::SetStripShown(strip, shown) => {
                let config = self.view.config(ctx.props().view);
                self.view
                    .set_config(ctx.props().view, config.with_shown(strip, shown));
                false
            }
            Msg::ToggleDcaTargets(dca_id) => {
                let next = Feeding::Dca(dca_id);
                self.sends = (self.sends != Some(next)).then_some(next);
                true
            }
            Msg::SetSendRouted(bus_id, port, routed) => {
                // The natural fold either way: made, it is what every unset
                // route already means; broken, it is the map that assigns
                // nothing, which the route keeps rather than falling back to
                // routing everything again.
                let channels = if routed {
                    ChannelMap::AUTO
                } else {
                    ChannelMap::NONE
                };

                self.global.set_bus_input_channels(bus_id, port, channels);
                false
            }
            Msg::SetDcaRides(dca_id, target, rides) => {
                self.global.assign_dca(dca_id, target, rides);
                false
            }
            Msg::SetPage(group, page) => {
                if self.pages.insert(group, page) == Some(page) {
                    return false;
                }

                true
            }
            Msg::ToggleBusInputs(bus_id) => {
                // Pressing the bus already showing goes back to the inputs;
                // pressing a different one switches straight to it, without a
                // press in between where the section says nothing.
                let next = Feeding::Bus(bus_id);
                self.sends = (self.sends != Some(next)).then_some(next);

                true
            }
            // Sending a change renders nothing: the strip that raised it has
            // already moved its own control, and everything the surface draws
            // from the model follows when the change comes back.
            Msg::UpdateState(target, state) => {
                self.global
                    .update_state(target, state.gain, state.mute, state.solo);
                false
            }
            Msg::SetPortTrim(port_id, trim) => {
                self.global.set_port_trim(port_id, trim);
                false
            }
            Msg::SetPortPolarity(port_id, channel, inverted) => {
                self.global.set_port_polarity(port_id, channel, inverted);
                false
            }
            Msg::SetPortBalance(port_id, balance) => {
                self.global.set_port_balance(port_id, balance);
                false
            }
            Msg::SetBusBalance(bus_id, balance) => {
                self.global.set_bus_balance(bus_id, balance);
                false
            }
            Msg::SetBusInputBalance(bus_id, from_port, balance) => {
                self.global
                    .set_bus_input_balance(bus_id, from_port, balance);
                false
            }
            Msg::SetPortAnalyze(port_id, analyze) => {
                self.global.set_port_analyze(port_id, analyze);
                false
            }
            Msg::SetBusAnalyze(bus_id, analyze) => {
                self.global.set_bus_analyze(bus_id, analyze);
                false
            }
            Msg::SetBusInputAnalyze(bus_id, from_port, analyze) => {
                self.global
                    .set_bus_input_analyze(bus_id, from_port, analyze);
                false
            }
            Msg::SetPortMeter(port_id, meter) => {
                self.global.set_port_meter(port_id, meter);
                false
            }
            Msg::SetBusMeter(bus_id, meter) => {
                self.global.set_bus_meter(bus_id, meter);
                false
            }
            Msg::SetBusInputMeter(bus_id, from_port, meter) => {
                self.global.set_bus_input_meter(bus_id, from_port, meter);
                false
            }
            Msg::OpenConfig(target) => {
                // The editor is a window of the surface now, not a dialog this
                // component puts up over itself: one of them, aimed at whatever
                // was last pressed, and it stays where it was docked.
                self.open_windows.edit(target);
                false
            }
            Msg::RemovePort(direction, port_id) => {
                self.global.remove_port(direction, port_id);
                false
            }
            Msg::RemoveBus(bus_id) => {
                self.global.remove_bus(bus_id);
                false
            }
            Msg::RemoveDca(dca_id) => {
                self.global.remove_dca(dca_id);
                false
            }
            Msg::OpenRoutes(id) => {
                // Opens rather than toggles: pressing it on a different strip is
                // asking to see that strip's wiring, and a window already up on
                // another strip's is not an answer to that.
                self.open_windows.show(id);
                false
            }
            // The server names what it creates: it is what knows which names are
            // already taken. Everything else about a new port or bus is set
            // afterwards, from its own strip.
            Msg::AddPort(direction) => {
                self.global.add_port(direction, Kind::Mono);
                false
            }
            Msg::AddBus => {
                // A bus is a mix, and a mix is stereo unless there is a reason
                // for it not to be.
                self.global.add_bus(Kind::Stereo);
                false
            }
            Msg::AddDca => {
                self.global.add_dca();
                false
            }
            Msg::DragStart(strip) => {
                self.drag = Some(strip);
                self.over = None;
                true
            }
            Msg::DragOver(strip) => {
                // A strip can only be dropped among its own kind, and dropping
                // one on itself is not a move.
                let over = self
                    .drag
                    .filter(|drag| *drag != strip && drag.group() == strip.group())
                    .map(|_| Over::Strip(strip));

                if self.over == over {
                    return false;
                }

                self.over = over;
                true
            }
            Msg::Drop(target) => {
                let source = self.drag.take();
                self.over = None;

                let Some(source) = source.filter(|s| *s != target && s.group() == target.group())
                else {
                    return true;
                };

                // The server moves a strip by a signed number of places within
                // its own group, so a drop is the distance between where the
                // strip is and where the one under the pointer is.
                let Some(delta) = self.distance(source, target) else {
                    return true;
                };

                self.reorder(source, delta);
                true
            }
            Msg::DragEnd => {
                if self.drag.is_none() && self.over.is_none() {
                    return false;
                }

                self.drag = None;
                self.over = None;
                true
            }
            Msg::DragOverPage(group, page) => {
                // A page belongs to one run of strips, so only a strip of that
                // run can be sent to it.
                let over = self
                    .drag
                    .filter(|drag| drag.group() == group)
                    .map(|_| Over::Page(group, page));

                if self.over == over {
                    return false;
                }

                self.over = over;
                true
            }
            Msg::DragLeavePage(group, page) => {
                // Only if it is still this page: the pointer leaves one button
                // by entering the next, and the two events arrive in that order.
                if self.over != Some(Over::Page(group, page)) {
                    return false;
                }

                self.over = None;
                true
            }
            Msg::DropOnPage(group, page) => {
                let source = self.drag.take();
                self.over = None;

                let Some(source) = source.filter(|s| s.group() == group) else {
                    return true;
                };

                let Some(delta) = self.distance_to_page(ctx, group, page, source) else {
                    return true;
                };

                // A strip already standing last on the page it was dropped on
                // has nowhere to go. Unlike a drop on a strip, which cannot be
                // a strip's own place, this is a drop the surface will happily
                // offer — so it is refused here rather than sent as a move of
                // no places.
                if delta == 0 {
                    return true;
                }

                self.reorder(source, delta);
                true
            }
        }
    }

    fn rendered(&mut self, ctx: &Context<Self>, _: bool) {
        if ctx.props().ready {
            crate::e2e::page("page-mix");
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let buses = self.global.buses().borrow();
        let config = self.view.config(ctx.props().view);
        let editing = self.view.editing(ctx.props().view);

        // The sends feeding one bus, drawn where the input strips would be.
        //
        // This is a console's "send to fader": the same hands that were on the
        // inputs are now on what each of them is sending to the selected bus,
        // in the same places, so the gesture is a press rather than a hunt
        // across the surface.
        //
        // Locked, only routed sends are here — a send that is not routed has no
        // fader to ride. Unlocked, *every* input is, each carrying a button that
        // makes or breaks the route, so the surface that shows the sends is also
        // the one they are wired up on. An unrouted input's fader is its route's
        // default, which is what it will be the moment the button is pressed.
        let send_strips = |bus: &crate::state::Bus| -> Vec<Html> {
            let bus_id = bus.id;
            let ports = self.global.ports().borrow();
            let default_state = crate::state::BusInput::default();
            let mut links = Vec::new();

            for from in ports.values().filter(|p| p.direction == Direction::Input) {
                match bus.inputs.get(&from.id) {
                    Some(data) if data.enabled => links.push((from, data, true)),
                    // Not routed. Only worth a strip while the wiring is being
                    // changed, since there is nothing yet to ride.
                    _ if editing => links.push((from, &default_state, false)),
                    _ => {}
                }
            }

            links.sort_by_key(|(from, _, _)| (from.order, from.id));

            links
                .into_iter()
                .map(|(from, state, routed)| {
                    let port = from.id;
                    let target = ControlTarget::BusInput { bus: bus_id, port };

                    let base = MixPortState {
                        gain: state.fader.gain,
                        mute: state.fader.mute,
                        solo: state.fader.solo,
                    };

                    let ongain = ctx.link().callback(move |gain| {
                        Msg::UpdateState(target, MixPortState { gain, ..base })
                    });
                    let onmute = ctx.link().callback(move |mute| {
                        Msg::UpdateState(target, MixPortState { mute, ..base })
                    });
                    let onsolo = ctx.link().callback(move |solo| {
                        Msg::UpdateState(target, MixPortState { solo, ..base })
                    });
                    let onbalance = ctx
                        .link()
                        .callback(move |balance| Msg::SetBusInputBalance(bus_id, port, balance));

                    // Making the route uses the natural fold — left to left, right
                    // to right, mono to both sides, a pair summed into a mono bus —
                    // which is what `ChannelMap::AUTO` already means everywhere
                    // else. Anything finer is the routing matrix's to set; this is
                    // the press that says "this one feeds that one".
                    let linked = editing.then_some(routed);
                    let onlinked = ctx
                        .link()
                        .callback(move |linked| Msg::SetSendRouted(bus_id, port, linked));
                    let onanalyze = ctx
                        .link()
                        .callback(move |analyze| Msg::SetBusInputAnalyze(bus_id, port, analyze));
                    let onmeter = ctx
                        .link()
                        .callback(move |meter| Msg::SetBusInputMeter(bus_id, port, meter));
                    let onconfig = ctx
                        .link()
                        .callback(move |_| Msg::OpenConfig(ConfigTarget::BusInput(bus_id, port)));

                    // A source feeding a bus is a port, so its wiring is that port's
                    // own patchbay — the same window its strip in the input column
                    // opens, since it is the same port.
                    let routes = WindowId::Graph(GraphFilter::port(Direction::Input, port));
                    let onroutes = ctx.link().callback(move |()| Msg::OpenRoutes(routes));

                    // A route is balanced between the channels it is delivered
                    // into, which is now the bus itself, so it is the bus that has
                    // to have two sides.
                    let balance = bus.kind.is_stereo().then_some(state.balance);

                    // These strips stand for the input ports, so they keep what
                    // an input strip has: taken off the surface, or hidden from
                    // this view. A reduced strip here meant the same port could
                    // be removed in one section and not in the other, which is
                    // this section lying about what it is showing.
                    let strip = StripKey::Port(Direction::Input, port);
                    let shown = editing.then(|| config.shows(strip));
                    let onshown = ctx
                        .link()
                        .callback(move |shown| Msg::SetStripShown(strip, shown));
                    let onremove = Some(
                        ctx.link()
                            .callback(move |()| Msg::RemovePort(Direction::Input, port)),
                    );
                    let ondragstart = ctx.link().callback(move |()| Msg::DragStart(strip));
                    let ondragover = ctx.link().callback(move |()| Msg::DragOver(strip));
                    let ondrop = ctx.link().callback(move |()| Msg::Drop(strip));
                    let ondragend = ctx.link().callback(|()| Msg::DragEnd);

                    html! {
                        <Strip
                            key={format!("bus-input-{bus_id}-{port}")}
                            {ongain}
                            gain={state.fader.gain}
                            {balance}
                            {onbalance}
                            disabled={!ctx.props().ready}
                            name={from.name.clone()}
                            style={from.style}
                            feeds={bus.name.clone()}
                            channels={from.kind.channels()}
                            sample_source={SampleSource::BusInput(bus_id, port)}
                            {onmute}
                            mute={state.fader.mute}
                            {onsolo}
                            solo={state.fader.solo}
                            {onanalyze}
                            analyze={state.analyze}
                            // A send has no chain of its own for a tap to sit
                            // either side of, so it offers the two fader-relative
                            // points rather than four.
                            meter={Some(state.meter)}
                            meter_effects={false}
                            {onmeter}
                            {onconfig}
                            routes_icon={Some(routes.icon())}
                            {onroutes}
                            {linked}
                            {onlinked}
                            {shown}
                            {onshown}
                            {onremove}
                            reorder={self.reorder_of(ctx, strip)}
                            {ondragstart}
                            {ondragend}
                            {ondragover}
                            {ondrop}
                            control_target={target} />
                    }
                })
                .collect()
        };

        // The strips one DCA is riding, drawn where the input strips would be.
        //
        // The same gesture as a bus's sends, and the same place, but what a DCA
        // has is membership rather than a route: there is no per-assignment
        // fader, so what is drawn here is each strip's own fader with a button
        // saying whether this DCA rides it. Riding one does not move it, which
        // is exactly why it is safe to show the real fader.
        //
        // Only the input ports. A DCA can ride a bus too, and a bus says so on
        // its own strip in the group below, which is where a bus already is.
        let ride_strips = |dca: &crate::state::Dca| -> Vec<Html> {
            let dca_id = dca.id;
            let ports = self.global.ports().borrow();

            let mut on = ports
                .values()
                .filter(|p| p.direction == Direction::Input)
                .filter(|p| editing || dca.targets.contains(&api::DcaTarget::Port { id: p.id }))
                .collect::<Vec<_>>();

            on.sort_by_key(|p| (p.order, p.id));

            on.into_iter()
                .map(|p| {
                    let port_id = p.id;
                    let target = ControlTarget::Port { id: port_id };
                    let rides = api::DcaTarget::Port { id: port_id };

                    let base = MixPortState {
                        gain: p.fader.gain,
                        mute: p.fader.mute,
                        solo: p.fader.solo,
                    };

                    let ongain = ctx.link().callback(move |gain| {
                        Msg::UpdateState(target, MixPortState { gain, ..base })
                    });
                    let onmute = ctx.link().callback(move |mute| {
                        Msg::UpdateState(target, MixPortState { mute, ..base })
                    });
                    let onsolo = ctx.link().callback(move |solo| {
                        Msg::UpdateState(target, MixPortState { solo, ..base })
                    });
                    let onconfig = ctx
                        .link()
                        .callback(move |_| Msg::OpenConfig(ConfigTarget::Port(port_id)));

                    let linked = editing.then(|| dca.targets.contains(&rides));
                    let onlinked = ctx
                        .link()
                        .callback(move |linked| Msg::SetDcaRides(dca_id, rides, linked));

                    // See the sends section: these stand for the input ports,
                    // so they carry what an input strip carries.
                    let strip = StripKey::Port(Direction::Input, port_id);
                    let shown = editing.then(|| config.shows(strip));
                    let onshown = ctx
                        .link()
                        .callback(move |shown| Msg::SetStripShown(strip, shown));
                    let onremove = Some(
                        ctx.link()
                            .callback(move |()| Msg::RemovePort(Direction::Input, port_id)),
                    );
                    let ondragstart = ctx.link().callback(move |()| Msg::DragStart(strip));
                    let ondragover = ctx.link().callback(move |()| Msg::DragOver(strip));
                    let ondrop = ctx.link().callback(move |()| Msg::Drop(strip));
                    let ondragend = ctx.link().callback(|()| Msg::DragEnd);

                    html! {
                        <Strip
                            key={format!("dca-ride-{dca_id}-{port_id}")}
                            {ongain}
                            gain={p.fader.gain}
                            disabled={!ctx.props().ready}
                            name={p.name.clone()}
                            style={p.style}
                            channels={p.kind.channels()}
                            sample_source={SampleSource::Port(port_id)}
                            {onmute}
                            mute={p.fader.mute}
                            {onsolo}
                            solo={p.fader.solo}
                            {onconfig}
                            {linked}
                            {onlinked}
                            {shown}
                            {onshown}
                            {onremove}
                            reorder={self.reorder_of(ctx, strip)}
                            {ondragstart}
                            {ondragend}
                            {ondragover}
                            {ondrop}
                            control_target={target} />
                    }
                })
                .collect()
        };

        let direction_strips = |direction: Direction| {
            let shown = match direction {
                // Sends take the inputs' place, so asking for them is asking for
                // this section whatever the toggle says: a press that produced
                // nothing visible would read as a broken button, and the toggle
                // is about the input strips rather than about the slot they sit
                // in.
                Direction::Input => config.show_inputs || self.sends.is_some(),
                Direction::Output => config.show_outputs,
            };

            if !shown {
                return None;
            }

            // Send to fader. The section keeps its place and its shape and says
            // which bus it is showing, so what changed is legible without
            // hunting for what moved. Not paged: the sends are the routes that
            // exist rather than a run that grows, and a page control here would
            // be paging something the inputs beside it are not.
            if direction == Direction::Input
                && let Some(feeding) = self.sends
            {
                // The section is standing in for the inputs, so it wears the
                // icon of whatever it has been given over to rather than the
                // one the inputs would have had.
                let (title, icon, strips) = match feeding {
                    Feeding::Bus(bus_id) => {
                        let bus = buses.get(&bus_id)?;

                        (
                            self.l10n
                                .msg("mix-group-sends", &args([("bus", bus.name.as_str())])),
                            Group::Buses.icon(),
                            send_strips(bus),
                        )
                    }
                    Feeding::Dca(dca_id) => {
                        let dcas = self.global.dcas().borrow();
                        let dca = dcas.get(&dca_id)?;

                        (
                            self.l10n
                                .msg("mix-group-rides", &args([("dca", dca.name.as_str())])),
                            Group::Dcas.icon(),
                            ride_strips(dca),
                        )
                    }
                };

                return Some(html! {
                    <group>
                        <h4 class="group-title">
                            <span class={classes!("icon", icon)} aria-hidden="true" />
                            <span class="group-name" data-test="sends-title">{title}</span>
                        </h4>

                        <strips>
                            {for strips}
                        </strips>
                    </group>
                });
            }

            let ports = self.global.ports().borrow();
            let group = Group::Ports(direction);

            let of_direction = ports
                .values()
                .filter(|p| p.direction == direction)
                .collect::<Vec<_>>();

            // A hidden strip is drawn while the surface is unlocked, marked, and
            // gone once it is locked again. Filtering before paging so that a
            // locked page holds the strips it shows rather than gaps where the
            // hidden ones were.
            let of_direction = of_direction
                .into_iter()
                .filter(|p| editing || config.shows(StripKey::Port(direction, p.id)))
                .collect::<Vec<_>>();

            let (page, on_page) = self.page_of(ctx, group, &of_direction);

            Some(html! {
                <group>
                    <h4 class="group-title">
                        <span class={classes!("icon", group.icon())} aria-hidden="true" />
                        <span class="group-name">{direction.long()}</span>
                    </h4>

                    <strips>
                        {self.page_column(ctx, group, page, of_direction.len())}

                        {for on_page.iter().map(|p| {
                            let port_id = p.id;

                            let base = MixPortState {
                                gain: p.fader.gain,
                                mute: p.fader.mute,
                                solo: p.fader.solo,
                            };

                            let ongain = ctx.link().callback(move |gain| Msg::UpdateState(ControlTarget::Port { id: port_id }, MixPortState { gain, ..base }));
                            let onmute = ctx.link().callback(move |mute| Msg::UpdateState(ControlTarget::Port { id: port_id }, MixPortState { mute, ..base }));
                            let onsolo = ctx.link().callback(move |solo| Msg::UpdateState(ControlTarget::Port { id: port_id }, MixPortState { solo, ..base }));
                            let ontrim = ctx.link().callback(move |trim| Msg::SetPortTrim(port_id, trim));
                            let onpolarity = ctx.link().callback(move |(channel, inverted)| Msg::SetPortPolarity(port_id, channel, inverted));
                            let onbalance = ctx.link().callback(move |balance| Msg::SetPortBalance(port_id, balance));
                            let onanalyze = ctx.link().callback(move |analyze| Msg::SetPortAnalyze(port_id, analyze));
                            let onmeter = ctx.link().callback(move |meter| Msg::SetPortMeter(port_id, meter));
                            let onconfig = ctx.link().callback(move |_| Msg::OpenConfig(ConfigTarget::Port(port_id)));

                            let strip = StripKey::Port(direction, port_id);
                            let ondragstart = ctx.link().callback(move |()| Msg::DragStart(strip));
                            let ondragover = ctx.link().callback(move |()| Msg::DragOver(strip));
                            let ondrop = ctx.link().callback(move |()| Msg::Drop(strip));
                            let ondragend = ctx.link().callback(|()| Msg::DragEnd);

                            // A port's wiring is its column of its own side's
                            // patchbay, so the button goes to that side narrowed
                            // to it, and wears that window's icon.
                            let routes = WindowId::Graph(GraphFilter::port(direction, port_id));
                            let onroutes = ctx.link().callback(move |()| Msg::OpenRoutes(routes));

                            // The strip asks first and only calls this once it
                            // has an answer; see `Strip::onremove`.
                            let onremove = Some(ctx.link().callback(move |()| {
                                Msg::RemovePort(direction, port_id)
                            }));

                            let control_target = Some(ControlTarget::Port { id: port_id });
                            let host = ChainHost::Port { id: port_id };
                            let onplugins = ctx.link().callback(move |focus| Msg::TogglePlugins(host, focus));
                            let onpluginenabled = ctx.link().callback(move |(plugin_id, enabled)| Msg::SetPluginEnabled(host, plugin_id, enabled));
                            let onpluginplace = ctx.link().callback(move |(carried, insertion, position, transfer)| Msg::PlacePlugin(carried, host, insertion, position, transfer));
                            let onpluginadd = ctx.link().callback(move |(kind, insertion, position)| Msg::AddPlugin(host, kind, insertion, position));
                            let enabled_plugins =
                                self.global.plugins().borrow().enabled_count(host);

                            // Only an input port is trimmed; an output port has
                            // nothing ahead of its strip to correct.
                            let trim = matches!(direction, Direction::Input).then_some(p.trim);

                            // The other half of the head of the strip, and
                            // there for the same reason the trim is: only an
                            // input has anything arriving to correct.
                            let polarity =
                                matches!(direction, Direction::Input).then_some(p.polarity);

                            // Only a stereo port has two sides to sit between.
                            let balance = p.kind.is_stereo().then_some(p.balance);

                            // Hiding is the view's, so it is offered only while
                            // the surface is unlocked.
                            let shown = editing.then(|| config.shows(strip));
                            let onshown = ctx.link().callback(move |shown| Msg::SetStripShown(strip, shown));

                            html! {
                                <Strip
                                    key={format!("port-{port_id}")}
                                    {ongain}
                                    gain={p.fader.gain}
                                    {trim}
                                    {ontrim}
                                    {polarity}
                                    {onpolarity}
                                    {balance}
                                    {onbalance}
                                    disabled={!ctx.props().ready}
                                    name={p.name.clone()}
                                    style={p.style}
                                    channels={p.kind.channels()}
                                    sample_source={SampleSource::Port(port_id)}
                                    {onmute}
                                    mute={p.fader.mute}
                                    {onsolo}
                                    solo={p.fader.solo}
                                    {onanalyze}
                                    analyze={p.analyze}
                                    meter={Some(p.meter)}
                                    meter_effects={true}
                                    {onmeter}
                                    {onconfig}
                                    routes_icon={Some(routes.icon())}
                                    {onroutes}
                                    {onremove}
                                    {shown}
                                    {onshown}
                                    chain_host={host}
                                    plugins_open={self.open_windows.is_open(host)}
                                    {enabled_plugins}
                                    {onplugins}
                                    {onpluginenabled}
                                    {onpluginplace}
                                    {onpluginadd}
                                    {editing}
                                    chain={self.chain_of(host)}
                                    reorder={self.reorder_of(ctx, strip)}
                                    {ondragstart}
                                    {ondragend}
                                    {ondragover}
                                    {ondrop}
                                    {control_target} />
                            }
                        })}

                        if editing {
                            {self.add_strip(ctx, Add::Port(direction))}
                        }
                    </strips>
                </group>
            })
        };

        // A bus is one strip here, and only one: the sends feeding it are shown
        // where the inputs are, not beside it. See `sends`.
        //
        // A bus whose sends are on show is itself always shown, whatever the
        // Buses toggle says, because the bus strip carries the button that turns
        // them off again — hiding it would leave the surface stuck showing sends
        // with nothing to press.
        let bus_strips = |bus: &&crate::state::Bus| -> Vec<Html> {
            let bus_id = bus.id;

            if self.sends != Some(Feeding::Bus(bus_id)) && !config.show_buses {
                return Vec::new();
            }

            // Hidden in this view, and the surface locked: nothing to draw. The
            // bus showing its sends is the exception, since it carries the
            // button that puts the inputs back.
            if !editing
                && self.sends != Some(Feeding::Bus(bus_id))
                && !config.shows(StripKey::Bus(bus_id))
            {
                return Vec::new();
            }

            let host = ChainHost::Bus { id: bus_id };
            let enabled_plugins = self.global.plugins().borrow().enabled_count(host);

            let bus_strip = {
                let base = MixPortState {
                    gain: bus.fader.gain,
                    mute: bus.fader.mute,
                    solo: bus.fader.solo,
                };

                let target = ControlTarget::Bus { id: bus_id };

                let ongain = ctx
                    .link()
                    .callback(move |gain| Msg::UpdateState(target, MixPortState { gain, ..base }));
                let onmute = ctx
                    .link()
                    .callback(move |mute| Msg::UpdateState(target, MixPortState { mute, ..base }));
                let onsolo = ctx
                    .link()
                    .callback(move |solo| Msg::UpdateState(target, MixPortState { solo, ..base }));
                let onanalyze = ctx
                    .link()
                    .callback(move |analyze| Msg::SetBusAnalyze(bus_id, analyze));
                let onmeter = ctx
                    .link()
                    .callback(move |meter| Msg::SetBusMeter(bus_id, meter));
                let onbalance = ctx
                    .link()
                    .callback(move |balance| Msg::SetBusBalance(bus_id, balance));
                let onconfig = ctx
                    .link()
                    .callback(move |_| Msg::OpenConfig(ConfigTarget::Bus(bus_id)));

                // A bus is not wired to the graph directly — what it is wired to
                // is the strips summed into it and the ports it feeds, which is
                // the routing matrix filtered to it.
                let routes = WindowId::Routing(RoutingFilter::bus(bus_id));
                let onroutes = ctx.link().callback(move |()| Msg::OpenRoutes(routes));

                // See the port strip's.
                let onremove = Some(ctx.link().callback(move |()| Msg::RemoveBus(bus_id)));

                let onplugins = ctx
                    .link()
                    .callback(move |focus| Msg::TogglePlugins(host, focus));
                let onpluginenabled = ctx.link().callback(move |(plugin_id, enabled)| {
                    Msg::SetPluginEnabled(host, plugin_id, enabled)
                });
                let onpluginplace =
                    ctx.link()
                        .callback(move |(carried, insertion, position, transfer)| {
                            Msg::PlacePlugin(carried, host, insertion, position, transfer)
                        });
                let onpluginadd = ctx.link().callback(move |(kind, insertion, position)| {
                    Msg::AddPlugin(host, kind, insertion, position)
                });
                let onsources = ctx.link().callback(move |()| Msg::ToggleBusInputs(bus_id));

                // While a DCA's assignments are on show, every bus says whether
                // that DCA rides it, in the same place a send says whether it
                // is routed. A bus is the one strip that cannot appear in the
                // inputs section, so this is where its answer goes.
                let rides = api::DcaTarget::Bus { id: bus_id };

                let (linked, onlinked) = match self.sends {
                    Some(Feeding::Dca(dca_id)) if editing => {
                        let dcas = self.global.dcas().borrow();
                        let linked = dcas
                            .get(&dca_id)
                            .is_some_and(|dca| dca.targets.contains(&rides));

                        (
                            Some(linked),
                            ctx.link()
                                .callback(move |linked| Msg::SetDcaRides(dca_id, rides, linked)),
                        )
                    }
                    _ => (None, Callback::noop()),
                };

                let strip = StripKey::Bus(bus_id);
                let shown = editing.then(|| config.shows(strip));
                let onshown = ctx
                    .link()
                    .callback(move |shown| Msg::SetStripShown(strip, shown));

                let ondragstart = ctx.link().callback(move |()| Msg::DragStart(strip));
                let ondragover = ctx.link().callback(move |()| Msg::DragOver(strip));
                let ondrop = ctx.link().callback(move |()| Msg::Drop(strip));
                let ondragend = ctx.link().callback(|()| Msg::DragEnd);

                // The bus balances the finished mix across the bus's own
                // channels, so only a stereo bus has sides to sit between.
                let balance = bus.kind.is_stereo().then_some(bus.balance);

                html! {
                    <Strip
                        key={format!("bus-{bus_id}")}
                        {ongain}
                        gain={bus.fader.gain}
                        {balance}
                        {onbalance}
                        disabled={!ctx.props().ready}
                        name={bus.name.clone()}
                        style={bus.style}
                        channels={bus.kind.channels()}
                        sample_source={SampleSource::Bus(bus_id)}
                        {onmute}
                        mute={bus.fader.mute}
                        {onsolo}
                        solo={bus.fader.solo}
                        {onanalyze}
                        analyze={bus.analyze}
                        meter={Some(bus.meter)}
                        meter_effects={true}
                        {onmeter}
                        {onconfig}
                        routes_icon={Some(routes.icon())}
                        {onroutes}
                        {onremove}
                        {shown}
                        {onshown}
                        {linked}
                        {onlinked}
                        sources={Some(self.sends == Some(Feeding::Bus(bus_id)))}
                        {onsources}
                        chain_host={host}
                        plugins_open={self.open_windows.is_open(host)}
                        {enabled_plugins}
                        {onplugins}
                        {onpluginenabled}
                        {onpluginplace}
                        {onpluginadd}
                        {editing}
                        chain={self.chain_of(host)}
                        reorder={self.reorder_of(ctx, strip)}
                        {ondragstart}
                        {ondragend}
                        {ondragover}
                        {ondrop}
                        control_target={target} />
                }
            };

            vec![bus_strip]
        };

        // A DCA is a fader and nothing else: no channel, no meter, no analyzer,
        // no chain, and nowhere it is wired to. What it *does* have — the strips
        // under it — is not a thing beside it on the surface, it is a list, and
        // that lives in the edit window with everything else set once.
        let dca_strip = |dca: &&crate::state::Dca| -> Html {
            let dca_id = dca.id;
            let target = ControlTarget::Dca { id: dca_id };

            let base = MixPortState {
                gain: dca.fader.gain,
                mute: dca.fader.mute,
                solo: dca.fader.solo,
            };

            let ongain = ctx
                .link()
                .callback(move |gain| Msg::UpdateState(target, MixPortState { gain, ..base }));
            let onmute = ctx
                .link()
                .callback(move |mute| Msg::UpdateState(target, MixPortState { mute, ..base }));
            let onsolo = ctx
                .link()
                .callback(move |solo| Msg::UpdateState(target, MixPortState { solo, ..base }));
            let onconfig = ctx
                .link()
                .callback(move |_| Msg::OpenConfig(ConfigTarget::Dca(dca_id)));
            let onremove = Some(ctx.link().callback(move |()| Msg::RemoveDca(dca_id)));

            let onsources = ctx.link().callback(move |()| Msg::ToggleDcaTargets(dca_id));

            let strip = StripKey::Dca(dca_id);
            let shown = editing.then(|| config.shows(strip));
            let onshown = ctx
                .link()
                .callback(move |shown| Msg::SetStripShown(strip, shown));

            let ondragstart = ctx.link().callback(move |()| Msg::DragStart(strip));
            let ondragover = ctx.link().callback(move |()| Msg::DragOver(strip));
            let ondrop = ctx.link().callback(move |()| Msg::Drop(strip));
            let ondragend = ctx.link().callback(|()| Msg::DragEnd);

            html! {
                <Strip
                    key={format!("dca-{dca_id}")}
                    {ongain}
                    gain={dca.fader.gain}
                    signal={false}
                    disabled={!ctx.props().ready}
                    name={dca.name.clone()}
                    style={dca.style}
                    {onmute}
                    mute={dca.fader.mute}
                    {onsolo}
                    solo={dca.fader.solo}
                    {onconfig}
                    {onremove}
                    {shown}
                    {onshown}
                    sources={Some(self.sends == Some(Feeding::Dca(dca_id)))}
                    {onsources}
                    reorder={self.reorder_of(ctx, strip)}
                    {ondragstart}
                    {ondragend}
                    {ondragover}
                    {ondrop}
                    control_target={target} />
            }
        };

        let mut inner = VList::default();
        inner.extend(direction_strips(Direction::Input));

        // A bus's own routes are shown beside it, so a page holds that many
        // buses rather than that many strips: paging by strip would cut a bus
        // off from the sends feeding it.
        let all_buses = buses.values().collect::<Vec<_>>();
        let (bus_page, shown_buses) = self.page_of(ctx, Group::Buses, &all_buses);
        let bus_group = shown_buses.iter().flat_map(bus_strips).collect::<Vec<_>>();

        // The group stands even with no bus in it, because the slot that makes
        // the first one lives in it. Hiding the buses hides it too: a run of
        // strips nobody asked to see should not be held open by its own slot.
        if config.show_buses || !bus_group.is_empty() {
            inner.push(html! {
                <group>
                    <h4 class="group-title">
                        <span class={classes!("icon", Group::Buses.icon())} aria-hidden="true" />
                        <span class="group-name">{self.l10n.text("mix-group-buses")}</span>
                    </h4>
                    <strips>
                        {self.page_column(ctx, Group::Buses, bus_page, all_buses.len())}
                        {for bus_group}
                        if config.show_buses && editing {
                            {self.add_strip(ctx, Add::Bus)}
                        }
                    </strips>
                </group>
            });
        }

        inner.extend(direction_strips(Direction::Output));

        // Last on the surface, because a DCA is not a stage of the signal path
        // and putting it between two that are would read as though it were.
        let dcas = self.global.dcas().borrow();
        let all_dcas = dcas
            .values()
            .filter(|d| editing || config.shows(StripKey::Dca(d.id)))
            .collect::<Vec<_>>();

        if config.show_dcas {
            let (dca_page, shown_dcas) = self.page_of(ctx, Group::Dcas, &all_dcas);

            if !shown_dcas.is_empty() || editing {
                inner.push(html! {
                    <group>
                        <h4 class="group-title">
                            <span class={classes!("icon", Group::Dcas.icon())} aria-hidden="true" />
                            <span class="group-name">{self.l10n.text("mix-group-dcas")}</span>
                        </h4>
                        <strips>
                            {self.page_column(ctx, Group::Dcas, dca_page, all_dcas.len())}
                            {for shown_dcas.iter().map(dca_strip)}
                            if editing {
                                {self.add_strip(ctx, Add::Dca)}
                            }
                        </strips>
                    </group>
                });
            }
        }

        // Nothing but strips while the surface is locked. Which groups are on
        // show, how many at a time and what this view is called are decided
        // once and then left alone, so the row holding them appears only while
        // the surface is unlocked — the state in which the arrangement is being
        // made — rather than costing the surface a row of its height for good.
        // They were on a settings page, which meant changing what the mixer
        // shows with the mixer hidden behind the thing changing it.
        html! {
            <workspace>
                {self.edit_bar(ctx, &config)}

                <groups>
                    {inner}
                </groups>
            </workspace>
        }
    }
}

impl Mix {
    /// What this view shows, offered only while the surface is unlocked.
    ///
    /// Everything here is about the *view* rather than about the mix: a name to
    /// tell one tab from another, which runs of strips it holds, and how many of
    /// each it shows at a time. Nothing here changes a signal, which is exactly
    /// why it is behind the same lock that guards adding and removing strips.
    fn edit_bar(&self, ctx: &Context<Self>, config: &MixConfig) -> Html {
        if !self.view.editing(ctx.props().view) {
            return html!();
        }

        let link = ctx.link();
        let view = ctx.props().view;

        // One button per group rather than a hidden/shown pair. There are only
        // two states, so a pair spends twice the width to say the same thing and
        // asks which of them is lit to be read before it can be understood.
        let group = |label: &str, shown: bool, next: MixConfig| {
            let onclick = link.callback(move |_: MouseEvent| Msg::SetConfig(next.clone()));

            html! {
                <button
                    type="button"
                    class={classes!("form-toggle", shown.then_some("active"))}
                    aria-pressed={shown.to_string()}
                    {onclick}
                >
                    <span class={classes!("icon", if shown { "eye" } else { "eye-slash" })} />
                    <span>{self.l10n.text(label)}</span>
                </button>
            }
        };

        let sizes = PAGE_SIZES.iter().map(|&size| {
            let label = if size == PAGE_ALL {
                self.l10n.text("mixer-page-all")
            } else {
                size.to_string()
            };

            let next = MixConfig {
                page_size: size,
                ..config.clone()
            };

            let onclick = link.callback(move |_: MouseEvent| Msg::SetConfig(next.clone()));

            html! {
                <button
                    type="button"
                    data-test={format!("page-size-{size}")}
                    class={classes!("form-toggle", (config.page_size == size).then_some("active"))}
                    aria-pressed={(config.page_size == size).to_string()}
                    {onclick}
                >
                    {label}
                </button>
            }
        });

        // The name is the tab's, so it commits as it is typed rather than on a
        // button: a tab that is only renamed once the field is left is one that
        // still says the old thing while it is being read.
        let oninput = {
            let config = config.clone();

            link.callback(move |e: InputEvent| {
                let input: HtmlInputElement = e.target_unchecked_into();

                Msg::SetConfig(MixConfig {
                    name: input.value(),
                    ..config.clone()
                })
            })
        };

        html! {
            <mix-edit-bar>
                <input
                    class="input-text"
                    data-test="mix-name"
                    type="text"
                    placeholder={self.view.name_of(view, &self.l10n)}
                    value={config.name.clone()}
                    title={self.l10n.text("mix-name-hint")}
                    {oninput} />

                <span class="form-toggle-group row">
                    {group("mix-group-inputs", config.show_inputs, MixConfig {
                        show_inputs: !config.show_inputs,
                        ..config.clone()
                    })}
                    {group("mix-group-buses", config.show_buses, MixConfig {
                        show_buses: !config.show_buses,
                        ..config.clone()
                    })}
                    {group("mix-group-outputs", config.show_outputs, MixConfig {
                        show_outputs: !config.show_outputs,
                        ..config.clone()
                    })}
                    {group("mix-group-dcas", config.show_dcas, MixConfig {
                        show_dcas: !config.show_dcas,
                        ..config.clone()
                    })}
                </span>

                <span class="form-toggle-group row" title={self.l10n.text("mixer-page-size-hint")}>
                    { for sizes }
                </span>
            </mix-edit-bar>
        }
    }

    /// Where a strip sits within its own group, counting only the strips it is
    /// ordered against.
    fn index(&self, strip: StripKey) -> Option<usize> {
        match strip {
            StripKey::Port(direction, port_id) => self
                .global
                .ports()
                .borrow()
                .values()
                .filter(|p| p.direction == direction)
                .position(|p| p.id == port_id),
            StripKey::Bus(bus_id) => self
                .global
                .buses()
                .borrow()
                .values()
                .position(|b| b.id == bus_id),
            StripKey::Dca(dca_id) => self
                .global
                .dcas()
                .borrow()
                .values()
                .position(|d| d.id == dca_id),
        }
    }

    /// How long the run a group is ordered within is, counted over exactly what
    /// [`Self::index`] counts positions in.
    fn run_len(&self, group: Group) -> usize {
        match group {
            Group::Ports(direction) => self
                .global
                .ports()
                .borrow()
                .values()
                .filter(|p| p.direction == direction)
                .count(),
            Group::Buses => self.global.buses().borrow().values().count(),
            Group::Dcas => self.global.dcas().borrow().values().count(),
        }
    }

    /// How far `source` has to move to land where `target` stands.
    fn distance(&self, source: StripKey, target: StripKey) -> Option<i32> {
        let source = i32::try_from(self.index(source)?).ok()?;
        let target = i32::try_from(self.index(target)?).ok()?;
        Some(target - source)
    }

    /// How far `source` has to move to land in the last place on `page`.
    ///
    /// Dropping on a page is "put this at the end of it", and everything
    /// between here and there shifting up to make room is what a plain signed
    /// move already does — a strip is taken out of the run before it is put
    /// back in, so the last place on a page is the same index whichever side
    /// the strip is coming from.
    ///
    /// The run is the whole of the group rather than what is on screen. That is
    /// only true because a strip can be dragged only while the surface is
    /// unlocked, and an unlocked surface hides none of them.
    fn distance_to_page(
        &self,
        ctx: &Context<Self>,
        group: Group,
        page: usize,
        source: StripKey,
    ) -> Option<i32> {
        let config = self.view.config(ctx.props().view);
        let (_, end) = config.page_range(page, self.run_len(group));

        let target = i32::try_from(end.checked_sub(1)?).ok()?;
        let source = i32::try_from(self.index(source)?).ok()?;
        Some(target - source)
    }

    /// Move a strip within its own run, both here and on the server.
    ///
    /// One place rather than one per kind of drop: a strip dropped on another
    /// and a strip dropped on a page differ in the distance they are given, not
    /// in what is done with it.
    fn reorder(&self, source: StripKey, delta: i32) {
        match source {
            StripKey::Port(direction, port_id) => {
                self.global.reorder_port(direction, port_id, delta)
            }
            StripKey::Bus(bus_id) => self.global.reorder_bus(bus_id, delta),
            StripKey::Dca(dca_id) => self.global.reorder_dca(dca_id, delta),
        }
    }

    /// The empty slot at the end of a run of strips, standing where the next one
    /// would, which adds one when it is pressed.
    ///
    /// Ports and buses are made and unmade from the surface they are used on
    /// rather than from pages of their own, so this is the only place either
    /// happens.
    fn add_strip(&self, ctx: &Context<Self>, what: Add) -> Html {
        let onclick = ctx.link().callback(move |_: MouseEvent| match what {
            Add::Port(direction) => Msg::AddPort(direction),
            Add::Bus => Msg::AddBus,
            Add::Dca => Msg::AddDca,
        });

        let title = match what {
            Add::Port(direction) => self.l10n.msg(
                "mix-add-port-hint",
                &args([("direction", direction.port_name())]),
            ),
            Add::Bus => self.l10n.text("mix-add-bus-hint"),
            Add::Dca => self.l10n.text("mix-add-dca-hint"),
        };

        // The group's heading already says what this run holds, so the slot only
        // has to say what pressing it does.
        html! {
            <add-strip data-test={match what {
                Add::Port(Direction::Input) => "add-input",
                Add::Port(Direction::Output) => "add-output",
                Add::Bus => "add-bus",
                Add::Dca => "add-dca",
            }} {title} {onclick}>
                <span class="icon plus" />
                <span>{self.l10n.text("mix-add")}</span>
            </add-strip>
        }
    }

    /// A host's chain, as its strip lists it: in signal order, each effect
    /// saying which side of the fader it sits on.
    fn chain_of(&self, host: ChainHost) -> Rc<Vec<ChainSlot>> {
        Rc::new(
            self.global
                .plugins()
                .borrow()
                .chain(host)
                .iter()
                .map(|plugin| ChainSlot {
                    id: plugin.id,
                    kind: plugin.kind,
                    enabled: plugin.enabled,
                    post_fader: plugin.insertion.is_post_fader(),
                })
                .collect(),
        )
    }

    /// The page of a group that is on screen, and the strips it holds.
    ///
    /// The page is clamped rather than corrected: strips come and go without
    /// anyone turning a page, and a group that has shrunk past where you were
    /// looking should show its last page, not nothing at all.
    fn page_of<'a, T>(&self, ctx: &Context<Self>, group: Group, all: &'a [T]) -> (usize, &'a [T]) {
        let config = self.view.config(ctx.props().view);
        let page = self
            .pages
            .get(&group)
            .copied()
            .unwrap_or(0)
            .min(config.pages(all.len()) - 1);

        let (start, end) = config.page_range(page, all.len());
        (page, &all[start..end])
    }

    /// The pages of a group, standing where its first strip would, or nothing
    /// at all when the group fits on one page.
    ///
    /// A button names the strips on its page rather than its own number,
    /// because a surface is read by where a strip is and not by how the run
    /// happens to have been cut. It is also where a strip is dropped to send it
    /// to the end of that page, which is the only way to move one onto a page
    /// that is not on screen — the chevrons this replaces meant carrying a
    /// strip to the edge, turning the page, and picking it up again.
    ///
    /// Turning a page is not arranging anything, so the column is here whether
    /// or not the surface is unlocked. Only the dropping is behind the lock,
    /// which costs nothing, since that is also the only state a strip can be
    /// picked up in.
    fn page_column(&self, ctx: &Context<Self>, group: Group, page: usize, total: usize) -> Html {
        let config = self.view.config(ctx.props().view);
        let pages = config.pages(total);

        if pages <= 1 {
            return Html::default();
        }

        let link = ctx.link();
        let editing = self.view.editing(ctx.props().view);

        let button = |to: usize| {
            let (from, until) = config.page_label(to, total)?;

            let onclick = link.callback(move |_: MouseEvent| Msg::SetPage(group, to));

            let mut title = self
                .l10n
                .msg("mix-page-hint", &args([("from", from), ("to", until)]));

            if editing {
                title.push_str(&self.l10n.text("mix-page-drop"));
            }

            let (ondragover, ondragleave, ondrop) = if editing {
                let ondragover = link.callback(move |event: DragEvent| {
                    // Without this the browser refuses the drop outright.
                    event.prevent_default();
                    event.stop_propagation();

                    if let Some(transfer) = event.data_transfer() {
                        transfer.set_drop_effect("move");
                    }

                    Msg::DragOverPage(group, to)
                });

                let ondragleave = link.callback(move |_: DragEvent| Msg::DragLeavePage(group, to));

                let ondrop = link.callback(move |event: DragEvent| {
                    event.prevent_default();
                    event.stop_propagation();
                    Msg::DropOnPage(group, to)
                });

                (Some(ondragover), Some(ondragleave), Some(ondrop))
            } else {
                (None, None, None)
            };

            let active = to == page;

            // One line and one text: a range broken across two of them reads as
            // two separate numbers. The square is sized from this rather than
            // the other way round; see `page` in the stylesheet. A page holding
            // one strip is one number, because `9-9` says twice what `9` does.
            let label = if from == until {
                from.to_string()
            } else {
                format!("{from}–{until}")
            };

            Some(html! {
                <page
                    key={to}
                    data-test="mix-page"
                    class={classes!(
                        active.then_some("active"),
                        (self.over == Some(Over::Page(group, to))).then_some("target"),
                    )}
                    aria-current={active.then_some("true")}
                    {title}
                    {onclick}
                    {ondragover}
                    {ondragleave}
                    {ondrop}
                >
                    {label}
                </page>
            })
        };

        html! {
            <pages>
                {for (0..pages).filter_map(button)}
            </pages>
        }
    }

    /// How a strip should draw itself while a drag is in progress, or `None`
    /// when the surface is locked and there is no dragging to be done.
    fn reorder_of(&self, ctx: &Context<Self>, strip: StripKey) -> Option<Reorder> {
        if !self.view.editing(ctx.props().view) {
            return None;
        }

        Some(if self.drag == Some(strip) {
            Reorder::Source
        } else if self.over == Some(Over::Strip(strip)) {
            Reorder::Target
        } else {
            Reorder::Idle
        })
    }
}
