//! Every sidechain link there is, as a grid: which strip keys which detector.
//!
//! A routing matrix and this one look alike and are not the same shape. A source
//! may feed any number of buses, so routing is free toggles; a plugin has
//! exactly one detector, so a column here is **one-hot** — ticking a cell moves
//! the link rather than adding one, and ticking the one that is already on
//! breaks it. Radios rather than checkboxes, because that is what the model
//! allows and a grid that offered otherwise would be lying about it.
//!
//! What a link *is* beyond its two ends — the point on the source it is tapped
//! at, and the channels it folds — does not fit in a cell, so it is edited
//! beneath the grid for whichever link is being looked at. Expanding both axes a
//! channel at a time the way routing does would put those choices in the grid,
//! but it would also multiply a column that can only ever hold one tick.

use api::{ChainHost, ChannelMap, Direction, Insertion, PluginId, PluginKind, PortId, Sidechain};
use wasm_bindgen::UnwrapThrowExt;
use yew::prelude::*;

use crate::Global;
use crate::components::Toggle;
use crate::l10n::{L10n, args};
use crate::state::{Change, Listener};

/// One detector that can be keyed, and everything needed to name it on screen.
struct Detector {
    host: ChainHost,
    plugin: PluginId,
    kind: PluginKind,
    /// What the strip it runs on is called, which is how a column is read: the
    /// plugin's own name is its kind, and several strips have one of those.
    host_name: String,
    sidechain: Sidechain,
}

pub(crate) enum Msg {
    SetL10n(L10n),
    /// Something this component reads moved.
    Changed,
    /// Tick a cell: key that detector off that port, or break the link if it is
    /// the one already ticked.
    Toggle(ChainHost, PluginId, PortId),
    /// Look at one link's own settings, beneath the grid.
    Select(Option<(ChainHost, PluginId)>),
    /// Move where a link is tapped, leaving its source alone.
    SetTap(ChainHost, PluginId, Insertion),
    /// Reassign which of the source's channels reach which of the detector's.
    SetChannels(ChainHost, PluginId, ChannelMap),
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    pub(crate) ready: bool,
    /// The link this window opens onto: whatever it was last left looking at.
    ///
    /// A starting point rather than a controlled value — which link is being
    /// looked at is the window's own business while it is up — but every change
    /// is reported through `onselect`, so what the window decides is what comes
    /// back the next time it opens. The same arrangement an effects window uses
    /// for the slot it is editing.
    #[prop_or_default]
    pub(crate) focus: Option<(ChainHost, PluginId)>,
    /// Reports the link now being looked at, so the layout can remember it.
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
    /// Which link is being looked at beneath the grid.
    selected: Option<(ChainHost, PluginId)>,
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
            Msg::Toggle(host, plugin, port) => {
                let current = self.link_of(host, plugin);

                // A column holds one tick. Pressing the one that is already on
                // is how a link is broken, which is the only press left for it.
                let sidechain = if current.port == port {
                    Sidechain::NONE
                } else {
                    Sidechain::new(port, current.insertion, current.channels)
                };

                self.global.set_plugin_sidechain(host, plugin, sidechain);
                self.select(ctx, sidechain.is_keyed().then_some((host, plugin)));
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
            Msg::SetChannels(host, plugin, channels) => {
                let current = self.link_of(host, plugin);

                self.global.set_plugin_sidechain(
                    host,
                    plugin,
                    Sidechain::new(current.port, current.insertion, channels),
                );

                true
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let detectors = self.detectors();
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
                <div class="sidechains-empty">
                    {self.l10n.text(if detectors.is_empty() {
                        "sidechains-no-detectors"
                    } else {
                        "sidechains-no-sources"
                    })}
                </div>
            };
        }

        let header = detectors.iter().map(|d| {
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
                <section class="table-cell column-header">
                    <button
                        type="button"
                        class={classes!("btn", "sidechain-column", selected.then_some("active"))}
                        aria-pressed={selected.to_string()}
                        data-test="sidechain-column"
                        title={self.l10n.msg(
                            "sidechains-column",
                            &args([("kind", d.kind.label()), ("host", d.host_name.as_str())]),
                        )}
                        {onclick}
                    >
                        <span class="sidechain-column-kind">{d.kind.tag()}</span>
                        <span class="sidechain-column-host">{d.host_name.clone()}</span>
                    </button>
                </section>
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

                let onclick = ctx
                    .link()
                    .callback(move |()| Msg::Toggle(host, plugin, from_id));

                html! {
                    <section
                        class={classes!("table-cell", "middle", "route")}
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
                <section class="table-row">
                    <section class="table-cell row-header">
                        <port style={from.style.port_style()}>{from.name.clone()}</port>
                    </section>
                    { for cells }
                </section>
            }
        });

        html! {
            <div class="sidechains">
                <section class="table table-routing">
                    <section class="table-row">
                        <section class="table-cell corner">
                            <span class="btn btn-input disabled">
                                {self.l10n.text("sidechains-key")}
                            </span>
                        </section>
                        { for header }
                    </section>
                    { for rows }
                </section>

                {self.details(ctx, &detectors)}
            </div>
        }
    }
}

impl Sidechains {
    /// Look at one link, and say so, so that the layout remembers which one.
    ///
    /// Said on every change rather than only on a press: ticking a cell selects
    /// the link it made, and a window that reported only half of what it does
    /// would come back showing something nobody chose.
    fn select(&mut self, ctx: &Context<Self>, selected: Option<(ChainHost, PluginId)>) {
        if self.selected == selected {
            return;
        }

        self.selected = selected;
        ctx.props().onselect.emit(selected);
    }

    /// The link one detector currently has, or [`Sidechain::NONE`].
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

    /// Every plugin anywhere that declares a detector, in the order the strips
    /// holding them are read across the surface.
    fn detectors(&self) -> Vec<Detector> {
        let plugins = self.global.plugins().borrow();
        let ports = self.global.ports().borrow();
        let buses = self.global.buses().borrow();

        let mut found = Vec::new();

        for (host, chain) in plugins.all() {
            let host_name = match host {
                ChainHost::Port { id } => ports.get(&id).map(|p| p.name.clone()),
                ChainHost::Bus { id } => buses.get(&id).map(|b| b.name.clone()),
            };

            // A chain whose host this client has not been told about yet is
            // skipped rather than drawn against a blank: a column nobody can
            // name is a column nobody can aim at.
            let Some(host_name) = host_name else {
                continue;
            };

            for plugin in chain.iter().filter(|p| p.takes_sidechain()) {
                found.push(Detector {
                    host,
                    plugin: plugin.id,
                    kind: plugin.kind,
                    host_name: host_name.clone(),
                    sidechain: plugin.sidechain,
                });
            }
        }

        found
    }

    /// What the link being looked at is, beyond its two ends.
    ///
    /// Only ever shown for a link that exists: a tap point and a channel map on
    /// nothing are two controls that cannot be read, let alone answered.
    fn details(&self, ctx: &Context<Self>, detectors: &[Detector]) -> Html {
        let Some((host, plugin)) = self.selected else {
            return html! {
                <div class="sidechains-hint">{self.l10n.text("sidechains-hint")}</div>
            };
        };

        let Some(d) = detectors
            .iter()
            .find(|d| d.host == host && d.plugin == plugin)
            .filter(|d| d.sidechain.is_keyed())
        else {
            return html! {
                <div class="sidechains-hint">{self.l10n.text("sidechains-hint")}</div>
            };
        };

        let ports = self.global.ports().borrow();
        let source = ports.get(&d.sidechain.port);

        let source_name = source
            .map(|p| p.name.clone())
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

        let channels = (0..width).map(|from| {
            let cells = (0..width).map(|to| {
                let checked = map.get(from, to);
                let next = map.with(from, to, !checked);

                let onclick = ctx
                    .link()
                    .callback(move |()| Msg::SetChannels(host, plugin, next));

                html! {
                    <section class="table-cell middle route">
                        <Toggle {checked} {onclick} />
                    </section>
                }
            });

            html! {
                <section class="table-row">
                    <section class="table-cell row-header">
                        {source
                            .map(|p| p.channel_label(from))
                            .unwrap_or_else(|| from.to_string())}
                    </section>
                    { for cells }
                </section>
            }
        });

        html! {
            <div class="sidechains-detail" data-test="sidechain-detail">
                <header class="sidechains-detail-head">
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
                    <section class="table table-routing">
                        { for channels }
                    </section>
                }
            </div>
        }
    }
}
