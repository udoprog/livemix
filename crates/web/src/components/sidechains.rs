//! Every sidechain link there is, as two grids: what feeds a plugin, and where a
//! plugin's outputs go.
//!
//! The two sides of the same routing, and deliberately not the same shape.
//!
//! A **key** answers where one detector listens. A plugin has exactly one, so a
//! column there is **one-hot**: ticking a cell moves the link rather than adding
//! one, and ticking the one that is already on breaks it. Radios rather than
//! checkboxes, because that is what the model allows and a grid that offered
//! otherwise would be lying about it.
//!
//! A **tap** answers where one of a plugin's outputs is delivered. An output is a
//! source like any other source in this mixer, so it may feed as many
//! destinations as it is pointed at: free toggles, exactly as a routing matrix
//! has. The contrast is the point: the two grids sit one above the other, and a
//! reader who notices that one takes ticks and the other moves them has read the
//! model correctly.
//!
//! Both grids are read the same way round, sources down the side and
//! destinations along the top. What a link *is* beyond its two ends (the point
//! on the source a key is tapped at, the channels either folds) does not fit in
//! a cell, so it is edited beneath the grids for whichever plugin is being looked
//! at. One aim covers both, because they are two facts about one plugin and a
//! window that made you select it twice would be asking the same question twice.

use std::cell::RefCell;
use std::collections::HashMap;

use api::{ChainHost, ChannelMap, Direction, Insertion, PluginId, PluginKind, PortId, Sidechain};
use wasm_bindgen::UnwrapThrowExt;
use yew::prelude::*;

use crate::Global;
use crate::components::{Channel, SampleSource, Toggle};
use crate::l10n::{L10n, args};
use crate::state::{Change, Listener};

/// One plugin that can be keyed, or whose outputs can be delivered, and
/// everything needed to name it on screen.
struct Instance {
    host: ChainHost,
    plugin: PluginId,
    kind: PluginKind,
    /// What the strip it runs on is called, which is how a column is read: the
    /// plugin's own name is its kind, and several strips have one of those.
    host_name: String,
    /// How many channels pass through it, which is the width its outputs are
    /// delivered at: a plugin has no layout of its own, it has the strip's.
    width: usize,
    sidechain: Sidechain,
}

pub(crate) enum Msg {
    SetL10n(L10n),
    /// Something this component reads moved.
    Changed,
    /// Tick a key cell: key that detector off that port, or break the link if it
    /// is the one already ticked.
    ToggleKey(ChainHost, PluginId, PortId),
    /// Tick a tap cell: deliver that output to that port, or stop delivering it.
    ToggleTap(ChainHost, PluginId, u8, PortId),
    /// Look at one plugin's own settings, beneath the grids.
    Select(Option<(ChainHost, PluginId)>),
    /// Move where a key is tapped, leaving its source alone.
    SetTap(ChainHost, PluginId, Insertion),
    /// Reassign which of the source's channels reach which of the detector's.
    SetKeyChannels(ChainHost, PluginId, ChannelMap),
    /// Reassign which of the plugin's channels reach which of the port's.
    SetTapChannels(ChainHost, PluginId, u8, PortId, ChannelMap),
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    pub(crate) ready: bool,
    /// The plugin this window opens onto: whatever it was last left looking at.
    ///
    /// A starting point rather than a controlled value (which plugin is being
    /// looked at is the window's own business while it is up), but every change
    /// is reported through `onselect`, so what the window decides is what comes
    /// back the next time it opens. The same arrangement an effects window uses
    /// for the slot it is editing.
    #[prop_or_default]
    pub(crate) focus: Option<(ChainHost, PluginId)>,
    /// Reports the plugin now being looked at, so the layout can remember it.
    #[prop_or_default]
    pub(crate) onselect: Callback<Option<(ChainHost, PluginId)>>,
}

pub(crate) struct Sidechains {
    global: Global,
    _global_handle: ContextHandle<Global>,
    /// What this component watches. Held because dropping a listener is how you
    /// stop watching.
    _ports: Listener<Change<PortId>>,
    _buses: Listener<Change<api::BusId>>,
    _plugins: Listener<Change<ChainHost>>,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
    /// Which plugin is being looked at beneath the grids.
    selected: Option<(ChainHost, PluginId)>,
    /// The press each cell of the two grids carries, made once per cell.
    ///
    /// These presses already named their two ends and nothing else, so they were
    /// the same press on every render and were being built again each time
    /// regardless: strips down the side times detectors across the top, twice.
    /// The same memo the routing matrix and the patchbay keep.
    presses: RefCell<HashMap<Cell, Callback<()>>>,
}

/// One tick of one of the two grids: the plugin it belongs to, and the strip or
/// port at the other end of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Cell {
    /// A strip feeding a detector.
    Key(ChainHost, PluginId, PortId),
    /// One of a plugin's outputs delivered to an output port.
    Tap(ChainHost, PluginId, u8, PortId),
}

impl Component for Sidechains {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = ctx
            .link()
            .context::<Global>(Callback::noop())
            .expect_throw("missing global");

        let _ports = global.on_ports(ctx.link().callback(|_| Msg::Changed));
        let _buses = global.on_buses(ctx.link().callback(|_| Msg::Changed));
        let _plugins = global.on_plugins(ctx.link().callback(|_| Msg::Changed));

        let (l10n, _l10n_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetL10n))
            .expect_throw("missing l10n");

        Self {
            global,
            _global_handle,
            _ports,
            _buses,
            _plugins,
            l10n,
            _l10n_handle,
            selected: ctx.props().focus,
            presses: RefCell::new(HashMap::new()),
        }
    }

    fn changed(&mut self, ctx: &Context<Self>, old: &Self::Properties) -> bool {
        // A new aim is adopted; the one this window reported itself is already
        // what it is showing, so it arrives equal and changes nothing.
        if ctx.props().focus != old.focus {
            self.selected = ctx.props().focus;
        }

        ctx.props().ready != old.ready || ctx.props().focus != old.focus
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
            Msg::Changed => true,
            Msg::ToggleKey(host, plugin, port) => {
                let current = self.link_of(host, plugin);

                // A column holds one tick. Pressing the one that is already on
                // is how a link is broken, which is the only press left for it.
                let sidechain = if current.port == port {
                    Sidechain::NONE
                } else {
                    Sidechain::new(port, current.insertion, current.channels)
                };

                self.global.set_plugin_sidechain(host, plugin, sidechain);
                self.select(ctx, Some((host, plugin)));
                true
            }
            Msg::ToggleTap(host, plugin, output, port) => {
                // Unlike a key, this is a free toggle: what a press changes is
                // whether *this* pairing delivers, and every other one is left
                // exactly as it was.
                let routed = self.tap_of(host, plugin, output, port).is_some();

                let channels = if routed {
                    ChannelMap::NONE
                } else {
                    ChannelMap::AUTO
                };

                self.global
                    .set_plugin_tap(host, plugin, output, port, channels);
                self.select(ctx, Some((host, plugin)));
                true
            }
            Msg::Select(selected) => {
                self.select(ctx, selected);
                true
            }
            Msg::SetTap(host, plugin, insertion) => {
                let current = self.link_of(host, plugin);

                self.global.set_plugin_sidechain(
                    host,
                    plugin,
                    Sidechain::new(current.port, insertion, current.channels),
                );

                true
            }
            Msg::SetKeyChannels(host, plugin, channels) => {
                let current = self.link_of(host, plugin);

                self.global.set_plugin_sidechain(
                    host,
                    plugin,
                    Sidechain::new(current.port, current.insertion, channels),
                );

                true
            }
            Msg::SetTapChannels(host, plugin, output, port, channels) => {
                self.global
                    .set_plugin_tap(host, plugin, output, port, channels);
                true
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let instances = self.instances();

        html! {
            <div class="sidechains">
                {self.keys(ctx, &instances)}
                {self.taps(ctx, &instances)}
                {self.details(ctx, &instances)}
            </div>
        }
    }
}

impl Sidechains {
    /// The press one cell carries, made the first time that cell is drawn and
    /// handed out unchanged after that. See [`Sidechains::presses`].
    fn press(&self, ctx: &Context<Self>, cell: Cell) -> Callback<()> {
        self.presses
            .borrow_mut()
            .entry(cell)
            .or_insert_with(|| {
                ctx.link().callback(move |()| match cell {
                    Cell::Key(host, plugin, port) => Msg::ToggleKey(host, plugin, port),
                    Cell::Tap(host, plugin, output, port) => {
                        Msg::ToggleTap(host, plugin, output, port)
                    }
                })
            })
            .clone()
    }

    /// Look at one plugin, and say so, so that the layout remembers which one.
    ///
    /// Said on every change rather than only on a press: ticking a cell selects
    /// the plugin it belongs to, and a window that reported only half of what it
    /// does would come back showing something nobody chose.
    fn select(&mut self, ctx: &Context<Self>, selected: Option<(ChainHost, PluginId)>) {
        if self.selected == selected {
            return;
        }

        self.selected = selected;
        ctx.props().onselect.emit(selected);
    }

    /// The key one detector currently has, or [`Sidechain::NONE`].
    fn link_of(&self, host: ChainHost, plugin: PluginId) -> Sidechain {
        self.global
            .plugins()
            .borrow()
            .chain(host)
            .iter()
            .find(|p| p.id == plugin)
            .map(|p| p.sidechain)
            .unwrap_or(Sidechain::NONE)
    }

    /// The map one output delivers into one port with, if it delivers at all.
    ///
    /// A map that assigns nothing is not a tap: the row exists so that the
    /// channel grid has something to edit, and a grid cell has to say whether
    /// anything is actually reaching the destination rather than whether
    /// somebody once ticked it.
    fn tap_of(
        &self,
        host: ChainHost,
        plugin: PluginId,
        output: u8,
        port: PortId,
    ) -> Option<ChannelMap> {
        let plugins = self.global.plugins().borrow();
        let plugin = plugins.chain(host).iter().find(|p| p.id == plugin)?;
        let channels = plugin.tap(output, port)?;

        let ports = self.global.ports().borrow();
        let to = ports.get(&port).map(|p| p.kind.channels()).unwrap_or(1);
        let from = self.width_of(host);

        (!channels.resolve(from, to).is_empty(from, to)).then_some(channels)
    }

    /// How many channels pass through the plugins on one host.
    ///
    /// A plugin has no channel layout of its own; it processes whatever the
    /// strip hands it, so its outputs are that wide too.
    fn width_of(&self, host: ChainHost) -> usize {
        match host {
            ChainHost::Port { id } => self
                .global
                .ports()
                .borrow()
                .get(&id)
                .map(|p| p.kind.channels())
                .unwrap_or(1),
            ChainHost::Bus { id } => self
                .global
                .buses()
                .borrow()
                .get(&id)
                .map(|b| b.kind.channels())
                .unwrap_or(1),
        }
    }

    /// Every plugin anywhere, in the order the strips holding them are read
    /// across the surface.
    fn instances(&self) -> Vec<Instance> {
        let plugins = self.global.plugins().borrow();
        let ports = self.global.ports().borrow();
        let buses = self.global.buses().borrow();

        let mut found = Vec::new();

        for (host, chain) in plugins.all() {
            let named = match host {
                ChainHost::Port { id } => {
                    ports.get(&id).map(|p| (p.name.clone(), p.kind.channels()))
                }
                ChainHost::Bus { id } => {
                    buses.get(&id).map(|b| (b.name.clone(), b.kind.channels()))
                }
            };

            // A chain whose host this client has not been told about yet is
            // skipped rather than drawn against a blank: a row nobody can name
            // is a row nobody can aim at.
            let Some((host_name, width)) = named else {
                continue;
            };

            for plugin in chain.iter() {
                found.push(Instance {
                    host,
                    plugin: plugin.id,
                    kind: plugin.kind,
                    host_name: host_name.clone(),
                    width,
                    sidechain: plugin.sidechain,
                });
            }
        }

        found
    }

    /// A press that aims the detail panel at one plugin, worn as a grid header.
    ///
    /// The same press either way round: a detector is a column of the key grid
    /// and an output is a row of the tap grid, so the two differ in how they are
    /// turned and in nothing else. `output` names which of the plugin's outputs
    /// this header stands for, where there is one.
    fn header(&self, ctx: &Context<Self>, d: &Instance, output: Option<&'static str>) -> Html {
        let selected = self.selected == Some((d.host, d.plugin));
        let (host, plugin) = (d.host, d.plugin);

        let onclick = ctx.link().callback(move |_: MouseEvent| {
            Msg::Select(
                selected
                    .then_some(())
                    .xor(Some(()))
                    .map(|()| (host, plugin)),
            )
        });

        html! {
            <button
                type="button"
                class={classes!(
                    "btn",
                    "sidechain-column",
                    output.is_some().then_some("sidechain-row"),
                    selected.then_some("active"),
                )}
                aria-pressed={selected.to_string()}
                data-test={if output.is_some() { "sidechain-row" } else { "sidechain-column" }}
                title={self.l10n.msg(
                    "sidechains-column",
                    &args([("kind", d.kind.label()), ("host", d.host_name.as_str())]),
                )}
                {onclick}
            >
                <span class="sidechain-column-kind">{d.kind.tag()}</span>
                <span class="sidechain-column-host">{d.host_name.clone()}</span>
                if let Some(output) = output {
                    <span class="sidechain-column-output">{output}</span>
                }
            </button>
        }
    }

    /// The key grid: which strip feeds which detector. One tick per column.
    fn keys(&self, ctx: &Context<Self>, instances: &[Instance]) -> Html {
        let detectors = instances
            .iter()
            .filter(|d| dsp::descriptor(d.kind).takes_sidechain())
            .collect::<Vec<_>>();

        let ports = self.global.ports().borrow();

        let mut sources = ports
            .values()
            .filter(|p| p.direction == Direction::Input)
            .collect::<Vec<_>>();

        sources.sort_by_key(|p| (p.order, p.id));

        // Nothing to draw is worth saying out loud: an empty grid reads as a
        // broken window rather than as a mixer with no keyed detectors in it.
        if detectors.is_empty() || sources.is_empty() {
            return html! {
                <section class="sidechains-section">
                    <header class="sidechains-section-head">
                        {self.l10n.text("sidechains-keys")}
                    </header>
                    <div class="sidechains-empty">
                        {self.l10n.text(if detectors.is_empty() {
                            "sidechains-no-detectors"
                        } else {
                            "sidechains-no-sources"
                        })}
                    </div>
                </section>
            };
        }

        let header = detectors.iter().map(|d| {
            html! {
                <section class="matrix-cell matrix-col">{self.header(ctx, d, None)}</section>
            }
        });

        let rows = sources.iter().map(|from| {
            let from_id = from.id;

            let cells = detectors.iter().map(|d| {
                let (host, plugin) = (d.host, d.plugin);
                let checked = d.sidechain.port == from_id;

                // A plugin cannot be keyed off the strip it runs on: the link
                // would be the detector's own input by a longer name, and the
                // server answers such a request by breaking it.
                let own = matches!(host, ChainHost::Port { id } if id == from_id);

                let onclick = self.press(ctx, Cell::Key(host, plugin, from_id));

                html! {
                    <section
                        class={classes!("matrix-cell", "route")}
                        data-test="sidechain-cell"
                    >
                        if own {
                            <span class="sidechain-own" title={self.l10n.text("sidechains-own")}>
                                {"—"}
                            </span>
                        } else {
                            <Toggle {checked} {onclick} />
                        }
                    </section>
                }
            });

            html! {
                <section class="matrix-row">
                    <section class="matrix-cell matrix-side">
                        <Channel style={from.style} source={SampleSource::Port(from_id)}>
                            {from.name.clone()}
                        </Channel>
                    </section>
                    { for cells }
                </section>
            }
        });

        html! {
            <section class="sidechains-section">
                <header class="sidechains-section-head">
                    {self.l10n.text("sidechains-keys")}
                </header>
                <section
                    class="matrix"
                    style={format!("grid-template-columns: repeat({}, max-content);", detectors.len() + 1)}>
                    <section class="matrix-row">
                        // What the grid is about, said the way every matrix
                        // corner says it. "In" rather than "Key": what is being
                        // wired is the plugins' input side, and a plugin may
                        // have more than one input: the detector is the only
                        // one anything can be routed to today, which is a fact
                        // about the plugins and not about the grid.
                        <section class="matrix-cell matrix-corner">
                            <span class="matrix-axis">{self.l10n.text("matrix-in")}</span>
                        </section>
                        { for header }
                    </section>
                    { for rows }
                </section>
            </section>
        }
    }

    /// The tap grid: which plugin output is delivered to which output port.
    ///
    /// Rows are plugin outputs rather than plugins, because an output is what a
    /// tap names: a reverb's dry and its wet go to different places, which is
    /// the whole reason for having both.
    fn taps(&self, ctx: &Context<Self>, instances: &[Instance]) -> Html {
        let ports = self.global.ports().borrow();

        let mut destinations = ports
            .values()
            .filter(|p| p.direction == Direction::Output)
            .collect::<Vec<_>>();

        destinations.sort_by_key(|p| (p.order, p.id));

        if instances.is_empty() || destinations.is_empty() {
            return html! {
                <section class="sidechains-section">
                    <header class="sidechains-section-head">
                        {self.l10n.text("sidechains-taps")}
                    </header>
                    <div class="sidechains-empty">
                        {self.l10n.text(if instances.is_empty() {
                            "sidechains-no-plugins"
                        } else {
                            "sidechains-no-destinations"
                        })}
                    </div>
                </section>
            };
        }

        let header = destinations
            .iter()
            .map(|to| {
                html! {
                    // Stood on its side, like every other column head in the
                    // application: a destination's name is longer than the tick
                    // beneath it, and laid flat it widens the column until the
                    // grid is read by counting rather than by looking.
                    //
                    // The name is a `.name`, which is what actually turns: the
                    // band around it stays the ordinary way up so that anything
                    // ruled along it is still ruled along it. A bare label here
                    // is a head that is the right shape and the wrong way round.
                    <section class="matrix-cell matrix-col">
                        <Channel
                            vertical=true
                            style={to.style}
                            source={SampleSource::Port(to.id)}>
                            <span class="name">{to.name.clone()}</span>
                        </Channel>
                    </section>
                }
            })
            .collect::<Vec<_>>();

        let mut rows = Vec::new();

        for d in instances {
            for (index, out) in dsp::descriptor(d.kind).outputs.iter().enumerate() {
                let output = index as u8;

                let cells = destinations
                    .iter()
                    .map(|to| {
                        let (host, plugin, to_id) = (d.host, d.plugin, to.id);
                        let checked = self.tap_of(host, plugin, output, to_id).is_some();

                        // A plugin cannot tap into the port it runs on: that is
                        // a feedback path, since an output port's chains run
                        // after everything has already been mixed into it.
                        let own = matches!(host, ChainHost::Port { id } if id == to_id);

                        let onclick = self.press(ctx, Cell::Tap(host, plugin, output, to_id));

                        html! {
                            <section
                                class={classes!("matrix-cell", "route")}
                                data-test="sidechain-tap-cell"
                            >
                                if own {
                                    <span
                                        class="sidechain-own"
                                        title={self.l10n.text("sidechains-tap-own")}
                                    >
                                        {"—"}
                                    </span>
                                } else {
                                    <Toggle {checked} {onclick} />
                                }
                            </section>
                        }
                    })
                    .collect::<Vec<_>>();

                rows.push(html! {
                    <section class="matrix-row">
                        <section class="matrix-cell matrix-side">
                            {self.header(ctx, d, Some(out.name))}
                        </section>
                        { for cells }
                    </section>
                });
            }
        }

        html! {
            <section class="sidechains-section">
                <header class="sidechains-section-head">
                    {self.l10n.text("sidechains-taps")}
                </header>
                <section
                    class="matrix"
                    style={format!("grid-template-columns: repeat({}, max-content);", destinations.len() + 1)}>
                    <section class="matrix-row">
                        <section class="matrix-cell matrix-corner">
                            <span class="matrix-axis">{self.l10n.text("matrix-out")}</span>
                        </section>
                        { for header }
                    </section>
                    { for rows }
                </section>
            </section>
        }
    }

    /// What the plugin being looked at has beyond the ticks: where its key is
    /// tapped, and the channels either side of it folds.
    fn details(&self, ctx: &Context<Self>, instances: &[Instance]) -> Html {
        let hint = || {
            html! {
                <div class="sidechains-hint">{self.l10n.text("sidechains-hint")}</div>
            }
        };

        let Some((host, plugin)) = self.selected else {
            return hint();
        };

        let Some(d) = instances
            .iter()
            .find(|d| d.host == host && d.plugin == plugin)
        else {
            return hint();
        };

        let key = self.key_detail(ctx, d);
        let taps = self.tap_details(ctx, d);

        // Selected but wired nowhere is a real state (a plugin is selected the
        // moment a cell of its column is pressed, including the press that broke
        // its last link), and two empty headings say less than the hint does.
        if key.is_none() && taps.is_empty() {
            return hint();
        }

        html! {
            <div class="sidechains-detail" data-test="sidechain-detail">
                <header class="sidechains-detail-head">
                    {self.l10n.msg(
                        "sidechains-plugin",
                        &args([("kind", d.kind.label()), ("host", d.host_name.as_str())]),
                    )}
                </header>

                {key}
                { for taps }
            </div>
        }
    }

    /// Where one detector's key is tapped, and which channels it reads.
    ///
    /// Only ever shown for a key that exists: a tap point and a channel map on
    /// nothing are two controls that cannot be read, let alone answered.
    fn key_detail(&self, ctx: &Context<Self>, d: &Instance) -> Option<Html> {
        if !d.sidechain.is_keyed() {
            return None;
        }

        let (host, plugin) = (d.host, d.plugin);
        let ports = self.global.ports().borrow();
        let source = ports.get(&d.sidechain.port);

        let source_name = source
            .map(|p| AttrValue::from(p.name.clone()))
            .unwrap_or_else(|| self.l10n.text("fx-sidechain-missing"));

        let taps = Insertion::ALL.iter().copied().map(|insertion| {
            let active = d.sidechain.insertion.is_post_fader() == insertion.is_post_fader()
                && d.sidechain.insertion.has_effects() == insertion.has_effects();

            let onclick = ctx
                .link()
                .callback(move |_: MouseEvent| Msg::SetTap(host, plugin, insertion));

            html! {
                <button
                    type="button"
                    class={classes!("form-toggle", active.then_some("active"))}
                    aria-pressed={active.to_string()}
                    data-test="sidechain-tap"
                    data-insertion={insertion.short()}
                    {onclick}
                >
                    {insertion.label()}
                </button>
            }
        });

        // The channel grid is the source's width against the detector's, which
        // is the source's own: a detector is reading a level, so there is no
        // second layout for it to be folded onto.
        let width = source.map(|p| p.kind.channels()).unwrap_or(1);
        let map = d.sidechain.channels.resolve(width, width);

        let label = |index: usize| {
            source
                .map(|p| p.channel_label(index))
                .unwrap_or_else(|| index.to_string())
        };

        // Both axes are the source's own channels (a detector reads a level, so
        // there is no second layout to fold onto), which is why one labeller
        // names both.
        let channels = self.channel_grid(width, width, map, label, label, |next| {
            ctx.link()
                .callback(move |()| Msg::SetKeyChannels(host, plugin, next))
        });

        Some(html! {
            <section class="sidechains-detail-block">
                <header class="sidechains-detail-sub">
                    {self.l10n.msg(
                        "sidechains-detail",
                        &args([
                            ("source", source_name.as_str()),
                            ("kind", d.kind.label()),
                            ("host", d.host_name.as_str()),
                        ]),
                    )}
                </header>

                <div class="sidechains-detail-tap">
                    <span>{self.l10n.text("fx-sidechain-tap")}</span>
                    <div class="segmented-column">{ for taps }</div>
                </div>

                if width > 1 {
                    {channels}
                }
            </section>
        })
    }

    /// One block per output of this plugin that is actually delivering: which of
    /// its channels reach which of the destination's.
    fn tap_details(&self, ctx: &Context<Self>, d: &Instance) -> Vec<Html> {
        let ports = self.global.ports().borrow();
        let plugins = self.global.plugins().borrow();

        let Some(plugin) = plugins.chain(d.host).iter().find(|p| p.id == d.plugin) else {
            return Vec::new();
        };

        let outputs = dsp::descriptor(d.kind).outputs;
        let mut blocks = Vec::new();

        for tap in &plugin.taps {
            let Some(out) = outputs.get(tap.output as usize) else {
                continue;
            };

            let Some(port) = ports.get(&tap.port) else {
                continue;
            };

            let to = port.kind.channels();

            if self
                .tap_of(d.host, d.plugin, tap.output, tap.port)
                .is_none()
            {
                continue;
            }

            let (host, id, output, to_port) = (d.host, d.plugin, tap.output, tap.port);
            let map = tap.channels.resolve(d.width, to);

            // A mono plugin into a mono port has exactly one pairing and it is
            // already made, so the grid would be one cell that must not be
            // unticked. The head still says where the output goes.
            // Rows are the plugin's own channels, which it has because the strip
            // handed them to it, so they are named after the output rather than
            // after either port: "dry L" is what is being assigned, and the
            // header above already says which strip and which destination.
            let channels = (d.width > 1 || to > 1).then(|| {
                self.channel_grid(
                    d.width,
                    to,
                    map,
                    |index| match (d.width > 1, index) {
                        (false, _) => out.name.to_owned(),
                        (true, 0) => format!("{} L", out.name),
                        (true, _) => format!("{} R", out.name),
                    },
                    // The columns are the destination's channels, named by the
                    // port they belong to: what is being assigned is this
                    // output's channels *into* those, and a grid that named
                    // only one side of that is a grid you have to already know
                    // the answer to read.
                    |index| port.channel_label(index),
                    |next| {
                        ctx.link().callback(move |()| {
                            Msg::SetTapChannels(host, id, output, to_port, next)
                        })
                    },
                )
            });

            blocks.push(html! {
                <section class="sidechains-detail-block" data-test="sidechain-tap-detail">
                    <header class="sidechains-detail-sub">
                        {self.l10n.msg(
                            "sidechains-tap-detail",
                            &args([
                                ("kind", d.kind.label()),
                                ("host", d.host_name.as_str()),
                                ("output", out.name),
                                ("port", port.name.as_str()),
                            ]),
                        )}
                    </header>

                    {channels}
                </section>
            });
        }

        blocks
    }

    /// A `from` by `to` grid of channel assignments.
    ///
    /// Shared by both sides, because folding one layout onto another is one
    /// question however it is asked: a source's channels against a detector's,
    /// or a plugin's against a port's.
    ///
    /// Both axes are named. It is a matrix like the two above it and is read the
    /// same way (find the cell where two names meet), and it had labels down
    /// one side only, which left the ticks in it standing over columns that said
    /// nothing about which channel they were. The heads are turned like every
    /// other column head here, so a channel name lengthens the head instead of
    /// widening a column that is one tick wide.
    fn channel_grid(
        &self,
        from: usize,
        to: usize,
        map: ChannelMap,
        label: impl Fn(usize) -> String,
        into: impl Fn(usize) -> String,
        onclick: impl Fn(ChannelMap) -> Callback<()>,
    ) -> Html {
        let header = (0..to).map(|t| {
            html! {
                <section class="matrix-cell matrix-col">
                    <span class="vertical-label">{into(t)}</span>
                </section>
            }
        });

        let rows = (0..from).map(|f| {
            let cells = (0..to).map(|t| {
                let checked = map.get(f, t);
                let onclick = onclick(map.with(f, t, !checked));

                html! {
                    <section class="matrix-cell route">
                        <Toggle {checked} {onclick} />
                    </section>
                }
            });

            html! {
                <section class="matrix-row">
                    <section class="matrix-cell matrix-side">{label(f)}</section>
                    { for cells }
                </section>
            }
        });

        html! {
            <section
                class="matrix"
                style={format!("grid-template-columns: repeat({}, max-content);", to + 1)}>
                <section class="matrix-row">
                    <section class="matrix-cell matrix-corner" />
                    { for header }
                </section>
                { for rows }
            </section>
        }
    }
}
