use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use api::{BusId, ChainHost, ControlTarget, DcaId, Direction, Insertion, Kind, PluginId, PortId};
use musli_web::web03::prelude::*;
use wasm_bindgen::UnwrapThrowExt;
use yew::prelude::*;
use yew::virtual_dom::VList;

use crate::Global;
use crate::components::{ChainSlot, ConfigTarget, MixView, Reorder, SampleSource, Slider};
use crate::l10n::{L10n, args};
use crate::state::{Change, Listener};
use crate::ui::{GraphFilter, OpenWindows, RoutingFilter, WindowId};

/// A strip whose position on the surface is its own to choose, and so can be
/// dragged to a new one. Ordering runs per group, so a strip only ever lands
/// among its own kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Strip {
    Port(Direction, PortId),
    Bus(BusId),
    Dca(DcaId),
}

/// The run of strips a [`Strip`] is ordered within. Only strips sharing one can
/// be dropped on each other, and each is paged separately.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Group {
    Ports(Direction),
    Buses,
    Dcas,
}

impl Strip {
    #[inline]
    fn group(&self) -> Group {
        match *self {
            Strip::Port(direction, _) => Group::Ports(direction),
            Strip::Bus(_) => Group::Buses,
            Strip::Dca(_) => Group::Dcas,
        }
    }
}

/// What an empty slot at the end of a run of strips adds when pressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Add {
    Port(Direction),
    Bus,
    Dca,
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
    /// Move one effect within its chain, from the strip it sits on.
    ReorderPlugin(ChainHost, PluginId, Insertion, u32),
    /// Show or hide the sources feeding one bus.
    ToggleBusInputs(BusId),
    /// Turn one group to another page of its strips.
    SetPage(Group, usize),
    UpdateState(ControlTarget, MixPortState),
    SetPortTrim(PortId, f32),
    SetPortBalance(PortId, f32),
    SetBusBalance(BusId, f32),
    SetBusInputBalance(BusId, PortId, f32),
    SetPortAnalyze(PortId, bool),
    SetBusAnalyze(BusId, bool),
    SetBusInputAnalyze(BusId, PortId, bool),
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
    DragStart(Strip),
    DragOver(Strip),
    Drop(Strip),
    DragEnd,
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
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
    /// What to show and whether the surface is unlocked. Owned above the mixer
    /// because it is persisted: the surface comes back the way it was left.
    view: MixView,
    _view_handle: ContextHandle<MixView>,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
    /// The buses whose sources are shown. A bus in here always shows its own strip
    /// too: the routes feeding a bus are meaningless without the fader they all
    /// pass through.
    show_bus_inputs: BTreeSet<BusId>,
    /// Which page each group is turned to. Not remembered anywhere: a page is
    /// where you happen to be looking, not a setting.
    pages: BTreeMap<Group, usize>,
    /// The strip being dragged, and the one it is currently over. A drop moves
    /// the first into the second's place.
    drag: Option<Strip>,
    over: Option<Strip>,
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
            show_bus_inputs: ctx.props().bus.into_iter().collect(),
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
            self.show_bus_inputs.insert(bus);
        }

        ctx.props().ready != old.ready || ctx.props().bus != old.bus
    }

    #[inline]
    fn update(&mut self, _ctx: &Context<Self>, msg: Self::Message) -> bool {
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
                if view.config().page_size != self.view.config().page_size {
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
            Msg::ReorderPlugin(host, plugin_id, insertion, position) => {
                self.global
                    .reorder_plugin(host, plugin_id, insertion, position);
                false
            }
            Msg::SetPage(group, page) => {
                if self.pages.insert(group, page) == Some(page) {
                    return false;
                }

                true
            }
            Msg::ToggleBusInputs(bus_id) => {
                if !self.show_bus_inputs.remove(&bus_id) {
                    self.show_bus_inputs.insert(bus_id);
                }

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
                    .map(|_| strip);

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

                match source {
                    Strip::Port(direction, port_id) => {
                        self.global.reorder_port(direction, port_id, delta)
                    }
                    Strip::Bus(bus_id) => self.global.reorder_bus(bus_id, delta),
                    Strip::Dca(dca_id) => self.global.reorder_dca(dca_id, delta),
                }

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
        }
    }

    fn rendered(&mut self, ctx: &Context<Self>, _: bool) {
        if ctx.props().ready {
            crate::e2e::page("page-mix");
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let buses = self.global.buses().borrow();
        let config = self.view.config();
        let editing = self.view.editing();

        let direction_sliders = |direction: Direction| {
            let shown = match direction {
                Direction::Input => config.show_inputs,
                Direction::Output => config.show_outputs,
            };

            if !shown {
                return None;
            }

            let ports = self.global.ports().borrow();
            let group = Group::Ports(direction);

            let of_direction = ports
                .values()
                .filter(|p| p.direction == direction)
                .collect::<Vec<_>>();

            let (page, on_page) = self.page_of(group, &of_direction);
            let (previous, next) = self.pager(ctx, group, page, of_direction.len());

            Some(html! {
                <group>
                    <h4 class="group-title">
                        {previous}
                        <span class="group-name">{direction.long()}</span>
                        {next}
                    </h4>

                    <sliders>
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
                            let onbalance = ctx.link().callback(move |balance| Msg::SetPortBalance(port_id, balance));
                            let onanalyze = ctx.link().callback(move |analyze| Msg::SetPortAnalyze(port_id, analyze));
                            let onconfig = ctx.link().callback(move |_| Msg::OpenConfig(ConfigTarget::Port(port_id)));

                            let strip = Strip::Port(direction, port_id);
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
                            // has an answer; see `Slider::onremove`.
                            let onremove = Some(ctx.link().callback(move |()| {
                                Msg::RemovePort(direction, port_id)
                            }));

                            let control_target = Some(ControlTarget::Port { id: port_id });
                            let host = ChainHost::Port { id: port_id };
                            let onplugins = ctx.link().callback(move |focus| Msg::TogglePlugins(host, focus));
                            let onpluginenabled = ctx.link().callback(move |(plugin_id, enabled)| Msg::SetPluginEnabled(host, plugin_id, enabled));
                            let onpluginreorder = ctx.link().callback(move |(plugin_id, insertion, position)| Msg::ReorderPlugin(host, plugin_id, insertion, position));
                            let enabled_plugins =
                                self.global.plugins().borrow().enabled_count(host);

                            // Only an input port is trimmed; an output port has
                            // nothing ahead of its strip to correct.
                            let trim = matches!(direction, Direction::Input).then_some(p.trim);

                            // Only a stereo port has two sides to sit between.
                            let balance = p.kind.is_stereo().then_some(p.balance);

                            html! {
                                <Slider
                                    key={format!("port-{port_id}")}
                                    {ongain}
                                    gain={p.fader.gain}
                                    {trim}
                                    {ontrim}
                                    {balance}
                                    {onbalance}
                                    disabled={!ctx.props().ready}
                                    name={p.name.clone()}
                                    style={p.style}
                                    channel={p.channel}
                                    channels={p.kind.channels()}
                                    sample_source={SampleSource::Port(port_id)}
                                    {onmute}
                                    mute={p.fader.mute}
                                    {onsolo}
                                    solo={p.fader.solo}
                                    {onanalyze}
                                    analyze={p.analyze}
                                    {onconfig}
                                    routes_icon={Some(routes.icon())}
                                    {onroutes}
                                    {onremove}
                                    chain_host={host}
                                    plugins_open={self.open_windows.is_open(host)}
                                    {enabled_plugins}
                                    {onplugins}
                                    {onpluginenabled}
                                    {onpluginreorder}
                                    chain={self.chain_of(host)}
                                    reorder={self.reorder_of(strip)}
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
                    </sliders>
                </group>
            })
        };

        // A bus on a metering surface is the routes feeding it followed by its
        // own strip: the signal runs left to right, so the strip everything passes
        // through comes after the strips that pass through it.
        //
        // Showing a bus's routes always shows the bus itself, whatever the
        // Buses toggle says: a set of sends with no fader to land in is not a bus, and
        // the bus strip carries the button the routes are revealed from.
        let bus_sliders = |bus: &&crate::state::Bus| -> Vec<Html> {
            let bus_id = bus.id;
            let inputs_shown = self.show_bus_inputs.contains(&bus_id);

            if !inputs_shown && !config.show_buses {
                return Vec::new();
            }

            let ports = self.global.ports().borrow();
            let mut links = Vec::new();

            if inputs_shown {
                for (port_id, data) in bus.inputs.iter() {
                    if !data.enabled {
                        continue;
                    }

                    if let Some(from) = ports.get(port_id) {
                        links.push((from, data));
                    }
                }

                links.sort_by_key(|(from, _)| (from.order, from.id));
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
                let onpluginreorder =
                    ctx.link()
                        .callback(move |(plugin_id, insertion, position)| {
                            Msg::ReorderPlugin(host, plugin_id, insertion, position)
                        });
                let onsources = ctx.link().callback(move |()| Msg::ToggleBusInputs(bus_id));

                let strip = Strip::Bus(bus_id);
                let ondragstart = ctx.link().callback(move |()| Msg::DragStart(strip));
                let ondragover = ctx.link().callback(move |()| Msg::DragOver(strip));
                let ondrop = ctx.link().callback(move |()| Msg::Drop(strip));
                let ondragend = ctx.link().callback(|()| Msg::DragEnd);

                // The bus balances the finished mix across the bus's own
                // channels, so only a stereo bus has sides to sit between.
                let balance = bus.kind.is_stereo().then_some(bus.balance);

                html! {
                    <Slider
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
                        {onconfig}
                        routes_icon={Some(routes.icon())}
                        {onroutes}
                        {onremove}
                        sources={Some(inputs_shown)}
                        {onsources}
                        chain_host={host}
                        plugins_open={self.open_windows.is_open(host)}
                        {enabled_plugins}
                        {onplugins}
                        {onpluginenabled}
                        {onpluginreorder}
                        chain={self.chain_of(host)}
                        reorder={self.reorder_of(strip)}
                        {ondragstart}
                        {ondragend}
                        {ondragover}
                        {ondrop}
                        control_target={target} />
                }
            };

            let mut sliders = Vec::with_capacity(links.len() + 1);

            sliders.extend(links.into_iter().map(|(from, state)| {
                let port = from.id;
                let target = ControlTarget::BusInput { bus: bus_id, port };

                let base = MixPortState {
                    gain: state.fader.gain,
                    mute: state.fader.mute,
                    solo: state.fader.solo,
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
                let onbalance = ctx
                    .link()
                    .callback(move |balance| Msg::SetBusInputBalance(bus_id, port, balance));
                let onanalyze = ctx
                    .link()
                    .callback(move |analyze| Msg::SetBusInputAnalyze(bus_id, port, analyze));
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

                html! {
                    <Slider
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
                        {onconfig}
                        routes_icon={Some(routes.icon())}
                        {onroutes}
                        control_target={target} />
                }
            }));

            sliders.push(bus_strip);
            sliders
        };

        // A DCA is a fader and nothing else: no channel, no meter, no analyzer,
        // no chain, and nowhere it is wired to. What it *does* have — the strips
        // under it — is not a thing beside it on the surface, it is a list, and
        // that lives in the edit window with everything else set once.
        let dca_slider = |dca: &&crate::state::Dca| -> Html {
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

            let strip = Strip::Dca(dca_id);
            let ondragstart = ctx.link().callback(move |()| Msg::DragStart(strip));
            let ondragover = ctx.link().callback(move |()| Msg::DragOver(strip));
            let ondrop = ctx.link().callback(move |()| Msg::Drop(strip));
            let ondragend = ctx.link().callback(|()| Msg::DragEnd);

            html! {
                <Slider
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
                    reorder={self.reorder_of(strip)}
                    {ondragstart}
                    {ondragend}
                    {ondragover}
                    {ondrop}
                    control_target={target} />
            }
        };

        let mut inner = VList::default();
        inner.extend(direction_sliders(Direction::Input));

        // A bus's own routes are shown beside it, so a page holds that many
        // buses rather than that many strips: paging by strip would cut a bus
        // off from the sends feeding it.
        let all_buses = buses.values().collect::<Vec<_>>();
        let (bus_page, shown_buses) = self.page_of(Group::Buses, &all_buses);
        let bus_group = shown_buses.iter().flat_map(bus_sliders).collect::<Vec<_>>();

        // The group stands even with no bus in it, because the slot that makes
        // the first one lives in it. Hiding the buses hides it too: a run of
        // strips nobody asked to see should not be held open by its own slot.
        if config.show_buses || !bus_group.is_empty() {
            let (previous, next) = self.pager(ctx, Group::Buses, bus_page, all_buses.len());

            inner.push(html! {
                <group>
                    <h4 class="group-title">
                        {previous}
                        <span class="group-name">{self.l10n.text("mix-group-buses")}</span>
                        {next}
                    </h4>
                    <sliders>
                        {for bus_group}
                        if config.show_buses && editing {
                            {self.add_strip(ctx, Add::Bus)}
                        }
                    </sliders>
                </group>
            });
        }

        inner.extend(direction_sliders(Direction::Output));

        // Last on the surface, because a DCA is not a stage of the signal path
        // and putting it between two that are would read as though it were.
        let dcas = self.global.dcas().borrow();
        let all_dcas = dcas.values().collect::<Vec<_>>();

        if config.show_dcas {
            let (dca_page, shown_dcas) = self.page_of(Group::Dcas, &all_dcas);
            let (previous, next) = self.pager(ctx, Group::Dcas, dca_page, all_dcas.len());

            inner.push(html! {
                <group>
                    <h4 class="group-title">
                        {previous}
                        <span class="group-name">{self.l10n.text("mix-group-dcas")}</span>
                        {next}
                    </h4>
                    <sliders>
                        {for shown_dcas.iter().map(dca_slider)}
                        if editing {
                            {self.add_strip(ctx, Add::Dca)}
                        }
                    </sliders>
                </group>
            });
        }

        // Nothing but strips. Unlocking the surface is the mixer's titlebar's
        // to offer, and which groups are on show and how many at a time are the
        // mixer settings page's: those are decided once and then left alone, and
        // a toolbar holding them cost the surface a row of its height for good.
        html! {
            <workspace>
                <groups>
                    {inner}
                </groups>
            </workspace>
        }
    }
}

impl Mix {
    /// Where a strip sits within its own group, counting only the strips it is
    /// ordered against.
    fn index(&self, strip: Strip) -> Option<usize> {
        match strip {
            Strip::Port(direction, port_id) => self
                .global
                .ports()
                .borrow()
                .values()
                .filter(|p| p.direction == direction)
                .position(|p| p.id == port_id),
            Strip::Bus(bus_id) => self
                .global
                .buses()
                .borrow()
                .values()
                .position(|b| b.id == bus_id),
            Strip::Dca(dca_id) => self
                .global
                .dcas()
                .borrow()
                .values()
                .position(|d| d.id == dca_id),
        }
    }

    /// How far `source` has to move to land where `target` stands.
    fn distance(&self, source: Strip, target: Strip) -> Option<i32> {
        let source = i32::try_from(self.index(source)?).ok()?;
        let target = i32::try_from(self.index(target)?).ok()?;
        Some(target - source)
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
            <add-strip data-test="add-strip" {title} {onclick}>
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
    fn page_of<'a, T>(&self, group: Group, all: &'a [T]) -> (usize, &'a [T]) {
        let config = self.view.config();
        let page = self
            .pages
            .get(&group)
            .copied()
            .unwrap_or(0)
            .min(config.pages(all.len()) - 1);

        let (start, end) = config.page_range(page, all.len());
        (page, &all[start..end])
    }

    /// The two arrows a group is turned by, for the ends of its heading, or
    /// nothing at all when the group fits on one page.
    ///
    /// Which page of how many is on the arrows' own titles rather than between
    /// them. It is worth having, but not worth a heading's width, and a
    /// surface is read by the names of the strips on it, not by a page count.
    fn pager(&self, ctx: &Context<Self>, group: Group, page: usize, total: usize) -> (Html, Html) {
        let pages = self.view.config().pages(total);

        if pages <= 1 {
            return (Html::default(), Html::default());
        }

        let arrow = |to: usize, icon: &'static str, key: &'static str, enabled: bool| {
            let onclick = ctx
                .link()
                .callback(move |_: MouseEvent| Msg::SetPage(group, to));

            html! {
                <button
                    class="btn group-page-step"
                    disabled={!enabled}
                    title={self.l10n.msg(key, &args([("page", page + 1), ("pages", pages)]))}
                    {onclick}
                >
                    <span class={classes!("icon", icon)} />
                </button>
            }
        };

        (
            arrow(
                page.saturating_sub(1),
                "chevron-left",
                "mix-page-previous",
                page > 0,
            ),
            arrow(page + 1, "chevron-right", "mix-page-next", page + 1 < pages),
        )
    }

    /// How a strip should draw itself while a drag is in progress, or `None`
    /// when the surface is locked and there is no dragging to be done.
    fn reorder_of(&self, strip: Strip) -> Option<Reorder> {
        if !self.view.editing() {
            return None;
        }

        Some(if self.drag == Some(strip) {
            Reorder::Source
        } else if self.over == Some(strip) {
            Reorder::Target
        } else {
            Reorder::Idle
        })
    }
}
