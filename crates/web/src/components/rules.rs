//! The window where a link is written: a device rule saying which whole
//! devices one livemix port connects to, or a port rule saying what one channel
//! of it connects to, and what each currently reaches.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use api::{
    Direction, GlobalId, GraphLinkId, GraphNode, GraphPort, Layout, LinkTarget, ParseRuleError,
    PortId, Rule, Span, Style, crossing, crossing::Standing,
};

use sockel::{Align, ClusterProps, Gap, Justify, stack};
use web_sys::HtmlInputElement;
use yew::prelude::*;

use crate::Global;
use crate::class;
use crate::components::{
    BarHost, Channel, Choice, FilterBar, Inspector, RelatedItem, RelatedToolbar, SampleSource,
    Select, Toggle, channel_side, chip, graph, midi_devices, nodes,
};
use crate::ctx::link_ctx;
use crate::l10n::{Phrases, args};
use crate::state::{Change, GraphLink, Listener};
use crate::ui::{Help, OpenWindows, RulesFilter, WindowKind, direction_icon, graph_end_name};

/// What one rule in this window *is*.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum RuleId {
    Link(GraphLinkId),
}

/// What one *section* of this window is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RuleTarget {
    /// The device rules on a strip.
    Strip(PortId),
    /// The port rules on one channel of a strip.
    Channel(PortId, u32),
}

impl RuleTarget {
    fn port(self) -> PortId {
        match self {
            RuleTarget::Strip(port) | RuleTarget::Channel(port, _) => port,
        }
    }
}

pub(crate) enum Msg {
    SetL10n(Phrases),
    SetOpenWindows(OpenWindows),
    Filter(RuleTarget),
    ClearFilter,
    AddCondition(RuleId, String, String),
    Changed,
    Edit(RuleId, String),
    Commit(RuleId),
    Revert(RuleId),
    SetEnabled(GraphLinkId, bool),
    SetExclusive(GraphLinkId, bool),
    SetLayout(GraphLinkId, Layout),
    Remap(GraphLinkId, GlobalId),
    Reapply(GraphLinkId),
    Remove(RuleId),
    Add(RuleTarget),
    ToggleDetail(RuleId),
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    #[prop_or_default]
    pub(crate) filter: RulesFilter,
    /// The window's own related-toolbar squares -- the inspector, and a
    /// clear-filter when `filter` is narrowing the rules shown. Built by the
    /// window manager, which alone knows what "narrowed" means here.
    #[prop_or_default]
    pub(crate) tools: Vec<RelatedItem>,
    /// The place the window's chrome leaves for this page's menus, inside the
    /// one band it draws above the page. Held by the window manager, which
    /// alone owns that band. Empty where this page is not standing in a
    /// window, and the row then draws a band of its own.
    #[prop_or_default]
    pub(crate) menus: BarHost,
}

pub(crate) struct Rules {
    global: Global,
    _global_handle: Option<ContextHandle<Global>>,
    _ports: Listener<Change<PortId>>,
    _graph: Listener<()>,
    l10n: Phrases,
    _l10n_handle: Option<ContextHandle<Phrases>>,
    open_windows: OpenWindows,
    _open_windows_handle: Option<ContextHandle<OpenWindows>>,
    drafts: BTreeMap<RuleId, String>,
    /// The rules whose detail is opened under them.
    open: BTreeSet<RuleId>,
}

impl Component for Rules {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = link_ctx::<Self, Global>(ctx.link(), Callback::noop());

        let _ports = global.on_ports(ctx.link().callback(|_| Msg::Changed));
        let _graph = global.on_graph(ctx.link().callback(|()| Msg::Changed));

        let (l10n, _l10n_handle) = link_ctx(ctx.link(), ctx.link().callback(Msg::SetL10n));

        let (open_windows, _open_windows_handle) =
            link_ctx(ctx.link(), ctx.link().callback(Msg::SetOpenWindows));

        Self {
            global,
            _global_handle,
            _ports,
            _graph,
            l10n,
            _l10n_handle,
            open_windows,
            _open_windows_handle,
            drafts: BTreeMap::new(),
            open: BTreeSet::new(),
        }
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
            Msg::SetOpenWindows(open_windows) => {
                self.open_windows = open_windows;
                false
            }
            Msg::Filter(target) => {
                self.open_windows
                    .show(WindowKind::Rules(RulesFilter::port(target.port())));

                false
            }
            Msg::ClearFilter => {
                self.open_windows.show(WindowKind::Rules(RulesFilter::All));

                false
            }
            Msg::AddCondition(id, key, value) => {
                let Some(current) = self.current_rule(id) else {
                    return false;
                };

                let narrowed = Rule::all([current, Rule::equals(key, value)]);

                self.drafts.remove(&id);
                self.set_rule(id, narrowed);
                true
            }
            Msg::Changed => {
                let links = self.global.graph_links().borrow();

                self.drafts.retain(|id, draft| match id {
                    RuleId::Link(id) => links
                        .get(id)
                        .is_some_and(|gl| gl.rule.to_string() != *draft),
                });

                true
            }
            Msg::Edit(id, text) => {
                self.drafts.insert(id, text);
                true
            }
            Msg::Commit(id) => {
                let Some(draft) = self.drafts.get(&id) else {
                    return false;
                };

                let Ok(rule) = Rule::parse(draft) else {
                    return false;
                };

                self.drafts.remove(&id);
                self.set_rule(id, rule);
                true
            }
            Msg::Revert(id) => {
                self.drafts.remove(&id);
                true
            }
            Msg::SetEnabled(id, enabled) => {
                self.global.set_graph_link_enabled(id, enabled);
                true
            }
            Msg::SetExclusive(id, exclusive) => {
                self.global.set_graph_link_exclusive(id, exclusive);
                true
            }
            Msg::SetLayout(id, layout) => {
                self.global.set_graph_link_layout(id, layout);
                true
            }
            Msg::Remap(id, node) => {
                self.global.remap_graph_link(id, node, Vec::new());
                false
            }
            Msg::Reapply(id) => {
                self.global.reapply_graph_link(id);
                false
            }
            Msg::ToggleDetail(id) => {
                if !self.open.remove(&id) {
                    self.open.insert(id);
                }

                true
            }
            Msg::Remove(id) => {
                self.drafts.remove(&id);
                self.open.remove(&id);

                match id {
                    RuleId::Link(id) => {
                        if ctx.props().filter == RulesFilter::Link(id) {
                            let port = self
                                .global
                                .graph_links()
                                .borrow()
                                .get(&id)
                                .map(|gl| gl.port);

                            if let Some(port) = port {
                                self.open_windows
                                    .show(WindowKind::Rules(RulesFilter::port(port)));
                            }
                        }

                        self.global.remove_graph_link(id);
                    }
                }

                true
            }
            Msg::Add(target) => {
                match target {
                    RuleTarget::Strip(port) => {
                        self.global.add_graph_link_target(
                            port,
                            LinkTarget::Node {
                                layout: Layout::Auto,
                            },
                            Rule::never(),
                        );
                    }
                    RuleTarget::Channel(port, channel) => {
                        self.global.add_graph_link(port, channel, Rule::never());
                    }
                }

                true
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let filter = ctx.props().filter;

        let ports = self.global.ports().borrow();
        let graph_links = self.global.graph_links().borrow();

        let standings = match filter {
            RulesFilter::Crossing { port, channel, end } => self.crossing(port, channel, end),
            _ => BTreeMap::new(),
        };

        let only = match filter {
            RulesFilter::Link(id) => match graph_links.get(&id) {
                Some(_) => Some(BTreeSet::from([id])),
                None => Some(BTreeSet::new()),
            },
            RulesFilter::Device(node) => Some(self.catching(node, &graph_links)),
            RulesFilter::Crossing { .. } => Some(standings.keys().copied().collect()),
            RulesFilter::All | RulesFilter::Port(_) => None,
        };

        let on = only.as_ref().map(|only| {
            only.iter()
                .filter_map(|id| graph_links.get(id))
                .map(|gl| (gl.port, gl.channel()))
                .collect::<BTreeSet<_>>()
        });

        let shown = |port: PortId| match filter {
            RulesFilter::All => true,
            RulesFilter::Port(only) => port == only,
            RulesFilter::Link(_) | RulesFilter::Device(_) | RulesFilter::Crossing { .. } => on
                .as_ref()
                .is_some_and(|on| on.iter().any(|&(at, _)| at == port)),
        };

        let mut sections = Vec::new();

        for p in ports.values().filter(|p| shown(p.id)) {
            let devices = graph_links
                .values()
                .any(|gl| gl.port == p.id && gl.target.is_node());

            let wanted = match &on {
                Some(on) => on.contains(&(p.id, None)),
                None => devices || p.kind.channels() > 0,
            };

            if wanted {
                sections.push(self.devices(ctx, p, &graph_links, only.as_ref(), &standings));
            }

            let present = p.endpoint_count();

            let named = graph_links
                .values()
                .filter(|gl| gl.port == p.id)
                .filter_map(|gl| Some(gl.channel()? as usize + 1))
                .max()
                .unwrap_or(0);

            for channel in 0..present.max(named) {
                let channel = channel as u32;

                if on
                    .as_ref()
                    .is_some_and(|on| !on.contains(&(p.id, Some(channel))))
                {
                    continue;
                }

                let label = if (channel as usize) < present {
                    p.channel_label(channel as usize)
                } else {
                    p.absent_channel_label(channel as usize)
                };

                sections.push(self.section(
                    ctx,
                    RuleTarget::Channel(p.id, channel),
                    &label,
                    p.direction,
                    p.style,
                    (channel as usize) < present,
                    &graph_links,
                    only.as_ref(),
                    &standings,
                ));
            }
        }

        let nothing = match (filter, only.is_some()) {
            (RulesFilter::Crossing { .. }, _) => "rules-crossing-none",
            (_, true) => "rules-narrowed-none",
            (_, false) => "rules-no-port",
        };

        html! {
            <div class={classes!(stack(Gap::Tight), class::RULES_PAGE)}>
                <RelatedToolbar
                    label={self.l10n.text("window-tools-label")}
                    host={ctx.props().menus.clone()}
                    items={ctx.props().tools.clone()}
                />
                {self.filter_bar(ctx)}
                if sections.is_empty() {
                    <p class={class::EMPTY_PAGE} data-test="rules-none">{self.l10n.text(nothing)}</p>
                } else {
                    {for sections}
                }
            </div>
        }
    }
}

/// **What a device rule's line reads off its strip and the graph**: how wide
/// the strip's audio is, which devices there are, and every link, so what the
/// line says a rule wires is what the desk wires.
struct Device<'a> {
    port: PortId,
    width: usize,
    direction: Direction,
    nodes: &'a BTreeMap<GlobalId, GraphNode>,
    by_node: BTreeMap<GlobalId, Vec<&'a GraphPort>>,
    links: Vec<crossing::Link<'a>>,
}

impl Device<'_> {
    fn ports(&self, node: GlobalId) -> &[&GraphPort] {
        self.by_node.get(&node).map_or(&[][..], Vec::as_slice)
    }

    /// One device's audio channels facing the strip, in the order a layout
    /// counts them.
    fn channels(&self, node: GlobalId) -> Vec<&GraphPort> {
        crossing::device_channels(self.ports(node), self.direction)
    }

    /// The devices a rule names that have audio facing the strip.
    fn reached(&self, rule: &Rule) -> BTreeSet<GlobalId> {
        self.nodes
            .values()
            .filter(|node| rule.is_match(&node.props))
            .filter(|node| !self.channels(node.id).is_empty())
            .map(|node| node.id)
            .collect()
    }

    /// What one device rule wires to one device, as `(strip channel, device
    /// port)`.
    fn wired(&self, link: GraphLinkId, node: &GraphNode) -> Vec<(u32, GlobalId)> {
        crossing::device_wires(
            &self.links,
            self.port,
            self.width,
            node,
            self.ports(node.id),
        )
        .into_iter()
        .filter(|wire| wire.link == link)
        .map(|wire| (wire.channel, wire.ext))
        .collect()
    }

    /// Whether a port rule on this strip has taken a device over.
    fn taken(&self, node: &GraphNode) -> bool {
        crossing::taken_over(
            &self.links,
            self.port,
            self.width,
            node,
            self.ports(node.id),
        )
    }
}

impl Rules {
    /// **The device rules on one strip**, headed by the strip, and the press
    /// that adds another.
    fn devices(
        &self,
        ctx: &Context<Self>,
        p: &crate::state::Port,
        graph_links: &BTreeMap<GraphLinkId, GraphLink>,
        only: Option<&BTreeSet<GraphLinkId>>,
        standings: &BTreeMap<GraphLinkId, Standing>,
    ) -> Html {
        let nodes = self.global.graph_nodes().borrow();
        let graph_ports = self.global.graph_ports().borrow();

        let device = Device {
            port: p.id,
            width: p.kind.channels(),
            direction: p.direction,
            nodes: &nodes,
            by_node: crossing::ports_by_node(&graph_ports),
            links: graph_links
                .iter()
                .map(|(&id, gl)| gl.crossing(id))
                .collect(),
        };

        let mut rules = graph_links
            .iter()
            .filter(|(_, gl)| gl.port == p.id && gl.target.is_node())
            .filter(|&(&id, _)| only.is_none_or(|only| only.contains(&id)))
            .collect::<Vec<_>>();

        rules.sort_by_key(|(_, gl)| gl.seen);

        let rows = rules
            .into_iter()
            .map(|(&id, gl)| self.rule_row(ctx, id, gl, Some(&device), standings.get(&id).copied()))
            .collect::<Vec<_>>();

        let target = RuleTarget::Strip(p.id);
        let onadd = ctx.link().callback(move |_: MouseEvent| Msg::Add(target));
        let onfilter = ctx.link().callback(move |()| Msg::Filter(target));

        let title = self.l10n.text(match p.direction {
            Direction::Input => "rules-filter-input",
            Direction::Output => "rules-filter-output",
        });

        html! {
            <div class={classes!(stack(Gap::Tight), class::RULES_SECTION)} data-test="rules-devices">
                <div class={classes!(ClusterProps { gap: Gap::Normal, justify: Justify::Start, align: Align::Center, nowrap: true, ..Default::default() }.classes(), class::RULES_HEADING)}>
                    <Channel
                        class={class::RULES_PORT}
                        style={p.style}
                        source={SampleSource::Port(p.id)}
                        {title}
                        data_test="rules-device-filter"
                        onclick={onfilter}
                    >
                        <icon name={direction_icon(p.direction)} class={class::CHANNEL_GLYPH} />
                        <span>{p.name.clone()}</span>
                    </Channel>
                    <span class={class::RULES_HEADING_KIND}>{self.l10n.text("rules-devices-heading")}</span>
                </div>
                {for rows}
                if only.is_none() && p.kind.channels() > 0 {
                    <button
                        type="button"
                        class={class::RULES_GHOST}
                        title={self.l10n.text("rules-add-device-hint")}
                        data-test="rules-add-device"
                        onclick={onadd}
                    >
                        <icon name="plus" aria-hidden="true" />
                        <span>{self.l10n.text("rules-add-device")}</span>
                    </button>
                }
            </div>
        }
    }

    /// **The one choice a device rule's line carries**: how it lays a device
    /// over the strip.
    fn layout(&self, ctx: &Context<Self>, link: GraphLinkId, device: &Device<'_>) -> Html {
        let (current, rule) = {
            let links = self.global.graph_links().borrow();

            let Some(gl) = links.get(&link) else {
                return Html::default();
            };

            (gl.target.layout().unwrap_or_default(), gl.rule.clone())
        };

        let reached = device.reached(&rule);
        let first = reached.iter().next().map(|&node| device.channels(node));

        let widest = reached
            .iter()
            .map(|&node| device.channels(node).len())
            .max()
            .unwrap_or(0);

        let last = match current {
            Layout::From { channel } => widest.max(channel as usize + 1),
            Layout::Auto => widest,
        };

        let mut options = vec![
            Choice::new(Layout::Auto, self.l10n.text("rules-layout-auto"))
                .key("auto")
                .hint(self.l10n.text("rules-layout-auto-hint")),
        ];

        for at in 0..last {
            let name = first
                .as_ref()
                .and_then(|channels| channels.get(at))
                .and_then(|port| port.audio_channel());

            let label = match name {
                Some(name) => self.l10n.msg(
                    "rules-layout-from-named",
                    &args([("channel", (at + 1).to_string()), ("name", name.to_owned())]),
                ),
                None => self.l10n.msg(
                    "rules-layout-from",
                    &args([("channel", (at + 1).to_string())]),
                ),
            };

            options.push(
                Choice::new(Layout::From { channel: at as u32 }, label)
                    .key(format!("from-{}", at + 1)),
            );
        }

        let onchange = ctx
            .link()
            .callback(move |layout: Layout| Msg::SetLayout(link, layout));

        html! {
            <Select<Layout>
                class={class::RULES_LAYOUT}
                {current}
                {options}
                prompt={self.l10n.text("rules-layout")}
                help={self.l10n.text("rules-layout-hint")}
                test="rule-layout"
                {onchange}
            />
        }
    }

    /// What is worth saying about a device rule as it stands: that its strip
    /// has no audio, that port rules have taken a device it names over, or
    /// that it leaves some of a wider device unconnected.
    fn device_notices(&self, link: GraphLinkId, device: &Device<'_>) -> Html {
        let notice = |test: &'static str, text: AttrValue| {
            html! {
                <span class={class::RULES_NOTICE} data-test={test}>
                    <icon name="exclamation-triangle" class={classes!(class::RULES_NOTICE_ICON, class::WARNING)} aria-hidden="true" />
                    {text}
                </span>
            }
        };

        if device.width == 0 {
            return notice("rule-dormant", self.l10n.text("rules-dormant").into());
        }

        let Some(rule) = self
            .global
            .graph_links()
            .borrow()
            .get(&link)
            .map(|gl| gl.rule.clone())
        else {
            return Html::default();
        };

        let mut out = Vec::new();
        let reached = device.reached(&rule);

        let taken = reached
            .iter()
            .filter_map(|id| device.nodes.get(id))
            .find(|node| device.taken(node));

        if let Some(node) = taken {
            let name = nodes::label(&self.global, node.name().unwrap_or_default(), &node.label());
            out.push(notice(
                "rule-overridden",
                self.l10n
                    .msg("rules-overridden", &args([("device", name)]))
                    .into(),
            ));
        }

        let partial = reached
            .iter()
            .filter_map(|id| device.nodes.get(id))
            .find_map(|node| {
                let of = device.channels(node.id).len();
                let mut used = device
                    .wired(link, node)
                    .into_iter()
                    .map(|(_, ext)| ext)
                    .collect::<Vec<_>>();
                used.sort();
                used.dedup();

                (!used.is_empty() && used.len() < of).then_some((node, used.len(), of))
            });

        if let Some((node, used, of)) = partial {
            let name = nodes::label(&self.global, node.name().unwrap_or_default(), &node.label());
            out.push(notice(
                "rule-partial",
                self.l10n
                    .msg(
                        "rules-partial",
                        &args([
                            ("device", name),
                            ("used", used.to_string()),
                            ("of", of.to_string()),
                        ]),
                    )
                    .into(),
            ));
        }

        html! { <>{for out}</> }
    }

    /// The opened detail of one device rule: each device it names, what it
    /// wires of it, and the press that writes those wires out as port rules.
    fn wires(
        &self,
        ctx: &Context<Self>,
        link: GraphLinkId,
        device: &Device<'_>,
        found: BTreeSet<GlobalId>,
    ) -> Html {
        let count = found.len();

        let rows = found
            .into_iter()
            .filter_map(|id| device.nodes.get(&id))
            .map(|node| {
                let name =
                    nodes::label(&self.global, node.name().unwrap_or_default(), &node.label());

                let wired = device.wired(link, node);

                let text = if wired.is_empty() {
                    self.l10n
                        .text(if device.taken(node) {
                            "rules-detail-taken"
                        } else {
                            "rules-detail-unwired"
                        })
                        .to_string()
                } else {
                    wired
                        .iter()
                        .map(|&(channel, ext)| {
                            let from = device
                                .ports(node.id)
                                .iter()
                                .find(|port| port.id == ext)
                                .map(|port| port.label())
                                .unwrap_or_default();
                            let to = channel_side(channel as usize, device.width);

                            self.l10n
                                .msg("rules-detail-wire", &args([("from", from), ("to", to.to_owned())]))
                                .to_string()
                        })
                        .collect::<Vec<_>>()
                        .join(", ")
                };

                let node_id = node.id;
                let onremap = ctx
                    .link()
                    .callback(move |_: MouseEvent| Msg::Remap(link, node_id));

                html! {
                    <div class={classes!(ClusterProps { gap: Gap::Snug, justify: Justify::Start, align: Align::Center, nowrap: true, ..Default::default() }.classes(), class::RULES_WIRE)} data-test="rule-wires" key={node.id.to_string()}>
                        <span class={class::RULES_WIRE_DEVICE}>{name}</span>
                        <span class={classes!(class::RULES_WIRE_TEXT, class::FILL)} data-test="rule-wire-text">{text}</span>
                        if !wired.is_empty() {
                            <sockel::Button
                                class={class::RULES_REMAP}
                                variant={sockel::ButtonVariant::Quiet}
                                title={self.l10n.text("rules-remap-hint")}
                                testid="rule-remap"
                                onclick={onremap}
                            >
                                {self.l10n.text("rules-remap")}
                            </sockel::Button>
                        }
                    </div>
                }
            })
            .collect::<Vec<_>>();

        html! {
            <div class={classes!(stack(Gap::Tight), class::RULES_MATCHES)} data-test="rule-matches">
                <span class={class::RULES_MATCHES_HEADING}>
                    {self.l10n.msg("rules-device-matches", &args([("count", count)]))}
                    <Help text={self.l10n.text("rules-device-matches-hint")} />
                </span>
                if count == 0 {
                    <span class={class::EMPTY_NOTE} data-test="rule-no-matches">
                        {self.l10n.text("rules-device-matches-none")}
                    </span>
                } else {
                    {for rows}
                }
            </div>
        }
    }

    /// **What the window is narrowed to, and the one press that gives it back**,
    /// in the bar the routing window and the mixer narrow behind.
    fn filter_bar(&self, ctx: &Context<Self>) -> Option<Html> {
        let (label, name, style) = self.narrowed(ctx)?;

        let onclear = ctx.link().callback(|()| Msg::ClearFilter);

        Some(html! {
            <FilterBar
                label={self.l10n.text(label)}
                test="rules-showing-bar"
                label_test="rules-showing-text"
                clear_test="rules-showing-clear"
                {onclear}
            >
                {chip(name, style, "rules-showing-chip")}
            </FilterBar>
        })
    }

    /// What the window is narrowed *to*: how the narrowing reads, what the thing
    /// is called, and the colour it is drawn in everywhere else.
    ///
    /// A narrowing whose subject has since been removed still says so rather
    /// than falling silent. The bar is this window's only way back to every
    /// rule, and a window narrowed to a port that was unplugged is exactly
    /// when somebody needs it.
    fn narrowed(&self, ctx: &Context<Self>) -> Option<(&'static str, String, Style)> {
        let gone = || {
            (
                "rules-showing-gone",
                self.l10n.text("rules-showing-gone-name").to_string(),
                Style::EMPTY,
            )
        };

        let port_chip = |key, id| {
            let ports = self.global.ports().borrow();

            match ports.get(&id) {
                Some(port) => (key, port.name.clone(), port.style),
                None => gone(),
            }
        };

        match ctx.props().filter {
            RulesFilter::All => None,
            RulesFilter::Port(id) => Some(port_chip("rules-showing-port", id)),
            RulesFilter::Link(id) => {
                let port = self
                    .global
                    .graph_links()
                    .borrow()
                    .get(&id)
                    .map(|gl| gl.port);

                Some(match port {
                    Some(port) => port_chip("rules-showing-link", port),
                    None => gone(),
                })
            }
            RulesFilter::Crossing { port, end, .. } => {
                let ports = self.global.ports().borrow();

                let (Some(port), Some(device)) =
                    (ports.get(&port), graph_end_name(&self.global, end))
                else {
                    return Some(gone());
                };

                let name = self.l10n.msg(
                    "rules-showing-crossing-name",
                    &args([("device", device), ("name", port.name.clone())]),
                );

                Some(("rules-showing-crossing", name.to_string(), port.style))
            }
            RulesFilter::Device(id) => {
                let nodes = self.global.graph_nodes().borrow();

                let Some(node) = nodes.get(&id) else {
                    return Some(gone());
                };

                let published = node.name().unwrap_or_default();

                Some((
                    "rules-showing-device",
                    nodes::label(&self.global, published, &node.label()),
                    Style::EMPTY,
                ))
            }
        }
    }

    /// What a link's rule is *now*: the draft where one is being typed and
    /// parses, and what the link says otherwise.
    fn current_rule(&self, id: RuleId) -> Option<Rule> {
        if let Some(draft) = self.drafts.get(&id)
            && let Ok(rule) = Rule::parse(draft)
        {
            return Some(rule);
        }

        match id {
            RuleId::Link(id) => self
                .global
                .graph_links()
                .borrow()
                .get(&id)
                .map(|gl| gl.rule.clone()),
        }
    }

    /// **Every rule that makes or could make one crossing of the matrix**, and
    /// how each stands there.
    fn crossing(
        &self,
        port: PortId,
        channel: Option<u32>,
        end: crossing::Endpoints,
    ) -> BTreeMap<GraphLinkId, Standing> {
        let ports = self.global.ports().borrow();

        let Some(strip) = ports.get(&port) else {
            return BTreeMap::new();
        };

        graph::rules_at(
            &self.global.graph_ports().borrow(),
            &self.global.graph_nodes().borrow(),
            &self.global.graph_links().borrow(),
            end,
            strip.direction,
            port,
            channel,
            strip.kind,
            strip.midi_enabled,
        )
        .into_iter()
        .collect()
    }

    /// **Every rule that catches one device as the graph stands.**
    fn catching(
        &self,
        node: GlobalId,
        graph_links: &BTreeMap<GraphLinkId, GraphLink>,
    ) -> BTreeSet<GraphLinkId> {
        let nodes = self.global.graph_nodes().borrow();
        let ports = self.global.graph_ports().borrow();

        let Some(node) = nodes.get(&node) else {
            return BTreeSet::new();
        };

        let published = ports
            .values()
            .filter(|port| port.node == node.id)
            .map(|port| port.matched(node))
            .collect::<Vec<_>>();

        graph_links
            .iter()
            .filter(|(_, gl)| match gl.target {
                LinkTarget::Node { .. } => gl.rule.is_match(&node.props),
                LinkTarget::Port { .. } => published.iter().any(|port| gl.rule.is_match(port)),
            })
            .map(|(&id, _)| id)
            .collect()
    }

    /// Write a rule back.
    fn set_rule(&self, id: RuleId, rule: Rule) {
        match id {
            RuleId::Link(id) => self.global.set_graph_link_rule(id, rule),
        }
    }

    /// The rules on one channel of one port, and the button that adds another.
    #[allow(clippy::too_many_arguments)]
    fn section(
        &self,
        ctx: &Context<Self>,
        target: RuleTarget,
        label: &str,
        direction: Direction,
        style: Style,
        present: bool,
        graph_links: &BTreeMap<GraphLinkId, GraphLink>,
        only: Option<&BTreeSet<GraphLinkId>>,
        standings: &BTreeMap<GraphLinkId, Standing>,
    ) -> Html {
        let (port, channel) = match target {
            RuleTarget::Channel(port, channel) => (port, channel),
            RuleTarget::Strip(port) => (port, 0),
        };
        let midi = self
            .global
            .ports()
            .borrow()
            .get(&port)
            .is_some_and(|port| port.midi_enabled && channel as usize == port.kind.channels());

        let mut on_channel = graph_links
            .iter()
            .filter(|(_, gl)| gl.port == port && gl.channel() == Some(channel))
            .filter(|&(&id, _)| only.is_none_or(|only| only.contains(&id)))
            .collect::<Vec<_>>();

        on_channel.sort_by_key(|(_, gl)| gl.seen);

        let rows = on_channel
            .into_iter()
            .map(|(&id, gl)| self.rule_row(ctx, id, gl, None, standings.get(&id).copied()))
            .collect::<Vec<_>>();

        let onadd = ctx.link().callback(move |_: MouseEvent| Msg::Add(target));

        let onfilter = ctx.link().callback(move |()| Msg::Filter(target));

        let claimed = Rc::new(
            graph_links
                .values()
                .filter(|gl| gl.port == port && gl.channel() == Some(channel))
                .map(|gl| gl.rule.clone())
                .collect::<Vec<_>>(),
        );

        let arrow = direction_icon(direction);

        let title = self.l10n.text(match direction {
            Direction::Input => "rules-filter-input",
            Direction::Output => "rules-filter-output",
        });

        html! {
            <div class={classes!(stack(Gap::Tight), class::RULES_SECTION)}>
                <div class={classes!(ClusterProps { gap: Gap::Normal, justify: Justify::Start, align: Align::Center, nowrap: true, ..Default::default() }.classes(), class::RULES_HEADING)}>
                    <Channel
                        class={classes!(class::RULES_PORT, (!present).then_some(class::RULES_PORT_ABSENT))}
                        {style}
                        source={SampleSource::Port(port)}
                        channel={channel as usize}
                        {midi}
                        {title}
                        data_test="rules-filter"
                        onclick={onfilter}
                    >
                        <icon name={arrow} class={class::CHANNEL_GLYPH} />
                        <span>{label.to_owned()}</span>
                    </Channel>
                    if !present {
                        <span class={class::RULES_ABSENT} data-test="rules-absent">
                            <icon name="exclamation-triangle" class={classes!(class::RULES_NOTICE_ICON, class::WARNING)} aria-hidden="true" />
                            {self.l10n.text("rules-channel-absent")}
                        </span>
                    }
                </div>
                {for rows}
                if only.is_none() && present {
                    <div class={ClusterProps { gap: Gap::Snug, justify: Justify::Start, align: Align::Stretch, nowrap: true, ..Default::default() }.classes()}>
                        <button
                            type="button"
                            class={classes!(class::RULES_GHOST, class::FILL)}
                            title={self.l10n.text("rules-add-hint")}
                            data-test="rule-add"
                            onclick={onadd}
                        >
                            <icon name="plus" aria-hidden="true" />
                            <span>{self.l10n.text("rules-add")}</span>
                        </button>
                        if midi {
                            <midi_devices::AddDevice
                                port={port}
                                channel={channel}
                                rules={claimed}
                                test="rule-hardware"
                            />
                        }
                    </div>
                }
            </div>
        }
    }

    /// One rule: one line holding its text, how much it reaches and its
    /// presses, then what is wrong with it if anything. What it reaches stays
    /// folded under the line until it is opened.
    fn rule_row(
        &self,
        ctx: &Context<Self>,
        link: GraphLinkId,
        gl: &GraphLink,
        device: Option<&Device<'_>>,
        standing: Option<Standing>,
    ) -> Html {
        let id = RuleId::Link(link);
        let enabled = gl.enabled;
        let failed = gl.failed;
        let links_itself = enabled && gl.links_itself;
        let direction = gl.direction;
        let stored = gl.rule.to_string();
        let text = self.drafts.get(&id).cloned().unwrap_or(stored);

        let parsed = Rule::parse(&text);

        let oninput = ctx.link().callback(move |e: InputEvent| {
            let input: HtmlInputElement = e.target_unchecked_into();
            Msg::Edit(id, input.value())
        });

        let onblur = ctx.link().callback(move |_: FocusEvent| Msg::Commit(id));

        let onkeydown = ctx.link().batch_callback(move |e: KeyboardEvent| {
            match e.key().to_ascii_lowercase().as_str() {
                "enter" => Some(Msg::Commit(id)),
                "escape" => Some(Msg::Revert(id)),
                _ => None,
            }
        });

        let on = enabled;

        let found = parsed.as_ref().ok().map(|rule| match device {
            Some(device) => device.reached(rule),
            None => self.reached(rule, direction),
        });
        let open = found.is_some() && self.open.contains(&id);

        let detail = {
            let ontoggle = ctx
                .link()
                .callback(move |_: MouseEvent| Msg::ToggleDetail(id));
            let count = found.as_ref().map(BTreeSet::len);

            let title = match count {
                Some(count) => AttrValue::from(self.l10n.msg(
                    if open {
                        "rules-detail-close"
                    } else {
                        "rules-detail-open"
                    },
                    &args([("count", count)]),
                )),
                None => self.l10n.text("rules-detail-invalid").into(),
            };
            let title = match (device, count) {
                (Some(_), Some(count)) => AttrValue::from(self.l10n.msg(
                    if open {
                        "rules-device-detail-close"
                    } else {
                        "rules-device-detail-open"
                    },
                    &args([("count", count)]),
                )),
                _ => title,
            };

            html! {
                <sockel::Button
                    class={classes!(class::RULES_DETAIL, (count == Some(0)).then_some(class::NONE))}
                    variant={sockel::ButtonVariant::Quiet}
                    icon={html! {
                        <icon
                            name={if open { "chevron-down" } else { "chevron-right" }}
                            class={class::RULES_DETAIL_ICON}
                        />
                    }}
                    trailing=true
                    expanded={open}
                    disabled={count.is_none()}
                    {title}
                    testid="rule-detail"
                    data={count.map(|count| ("data-count", AttrValue::from(count.to_string()))).into_iter().collect::<Vec<_>>()}
                    onclick={ontoggle}
                >
                    if let Some(count) = count {
                        {count}
                    }
                </sockel::Button>
            }
        };

        let switch = {
            let onenabled = ctx
                .link()
                .callback(move |_: MouseEvent| Msg::SetEnabled(link, !on));

            html! {
                <Toggle
                    class={classes!(sockel::class::BUTTON, sockel::class::ICON, sockel::class::QUIET, class::ROW_PRESS, class::RULES_ACTION, (!on).then_some(class::OFF))}
                    title={self.l10n.text(if on { "rules-enabled-hint" } else { "rules-disabled-hint" })}
                    test="rule-enabled"
                    active={on}
                    pressed={on}
                    onclick={onenabled}
                >
                    <icon name={if on { "bolt" } else { "bolt-slash" }} class={class::TOGGLE_GLYPH} aria-hidden="true" />
                </Toggle>
            }
        };

        let exclusive = {
            let held = gl.exclusive;
            let onexclusive = ctx
                .link()
                .callback(move |_: MouseEvent| Msg::SetExclusive(link, !held));

            html! {
                <Toggle
                    class={classes!(sockel::class::BUTTON, sockel::class::ICON, sockel::class::QUIET, class::ROW_PRESS, class::RULES_ACTION, held.then_some(class::EXCLUSIVE))}
                    title={self.l10n.text(if held { "rules-exclusive-on-hint" } else { "rules-exclusive-off-hint" })}
                    test="rule-exclusive"
                    active={held}
                    pressed={held}
                    onclick={onexclusive}
                >
                    <icon name={if held { "lock-closed" } else { "lock-open" }} class={class::TOGGLE_GLYPH} aria-hidden="true" />
                </Toggle>
            }
        };

        let reapply = html! {
            <sockel::Button
                class={classes!(class::ROW_PRESS, class::RULES_ACTION, (enabled && failed).then_some(class::WANTED))}
                variant={sockel::ButtonVariant::Quiet}
                icon={html! { <icon name="arrow-path" /> }}
                title={self.l10n.text("rules-reapply-hint")}
                testid="rule-reapply"
                onclick={ctx.link().callback(move |_: MouseEvent| Msg::Reapply(link))}
            />
        };

        let remove = html! {
            <sockel::Button
                class={classes!(sockel::class::DANGER, class::ROW_PRESS, class::RULES_ACTION, links_itself.then_some(class::WANTED))}
                variant={sockel::ButtonVariant::Quiet}
                icon={html! { <icon name="trash" /> }}
                title={self.l10n.text("rules-remove-hint")}
                testid="rule-remove"
                onclick={ctx.link().callback(move |_: MouseEvent| Msg::Remove(id))}
            />
        };

        html! {
            <div class={classes!(stack(Gap::Tight), class::RULES_RULE, (!enabled).then_some(class::OFF))} key={link.to_string()}>
                <div class={classes!(ClusterProps { gap: Gap::Snug, justify: Justify::Start, align: Align::Center, nowrap: true, ..Default::default() }.classes(), class::RULES_RULE_LINE)}>
                    <input
                        class={classes!(
                            class::INPUT_TEXT,
                            class::INPUT_RULE,
                            class::SOFT_FIELD,
                            parsed.is_err().then_some(class::INVALID),
                            (!enabled).then_some(class::OFF),
                        )}
                        type="text"
                        spellcheck="false"
                        autocapitalize="off"
                        autocomplete="off"
                        value={text.clone()}
                        data-test="rule-input"
                        {oninput}
                        {onblur}
                        {onkeydown} />
                    if let Some(device) = device {
                        {self.layout(ctx, link, device)}
                    }
                    {detail}
                    {switch}
                    {exclusive}
                    {reapply}
                    {remove}
                </div>
                {self.problem(&text, parsed.as_ref().err())}

                if let Some(device) = device.filter(|_| enabled) {
                    {self.device_notices(link, device)}
                }

                {self.standing(standing)}

                if enabled && failed {
                    <span class={class::RULES_NOTICE} data-test="rule-failed">
                        <icon name="exclamation-triangle" class={classes!(class::RULES_NOTICE_ICON, class::DANGER)} aria-hidden="true" />
                        {self.l10n.text("rules-link-failed")}
                    </span>
                }

                if enabled {
                    {for gl.also_linked.iter().map(|also| self.also_linked(also, gl.exclusive))}
                }

                if links_itself {
                    <span class={class::RULES_NOTICE} data-test="rule-links-itself">
                        <icon name="information-circle" class={class::RULES_NOTICE_ICON} aria-hidden="true" />
                        {self.l10n.text("rules-links-itself")}
                    </span>
                }

                if let Some(found) = found.filter(|_| open) {
                    if let Some(device) = device {
                        {self.wires(ctx, link, device, found)}
                    } else {
                        {self.matches(ctx, id, found)}
                    }
                }
            </div>
        }
    }

    /// **Where else something a rule matches is connected**, and what would
    /// take it off there.
    fn also_linked(&self, also: &api::AlsoLinked, exclusive: bool) -> Html {
        let node = graph_end_name(&self.global, crossing::Endpoints::Node { id: also.node })
            .unwrap_or_else(|| self.l10n.text("rules-also-unnamed").to_string());

        let places = also
            .elsewhere
            .iter()
            .map(|place| match *place {
                api::Elsewhere::Strip { port } => self
                    .global
                    .ports()
                    .borrow()
                    .get(&port)
                    .map(|port| port.name.clone())
                    .unwrap_or_else(|| self.l10n.text("rules-also-unnamed").to_string()),
                api::Elsewhere::Node { node } => {
                    graph_end_name(&self.global, crossing::Endpoints::Node { id: node })
                        .unwrap_or_else(|| self.l10n.text("rules-also-unnamed").to_string())
                }
            })
            .collect::<Vec<_>>()
            .join(", ");

        let remedy = match also.unmoved {
            Some(api::Unmoved::NotDevice) => Some("rules-also-not-device"),
            Some(api::Unmoved::Refuses) => Some("rules-also-refuses"),
            Some(api::Unmoved::Partial) => Some("rules-also-partial"),
            Some(api::Unmoved::LinkDirectly) => Some("rules-also-link-directly"),
            None if !exclusive => Some("rules-also-exclusive"),
            None => None,
        };

        let line = self.l10n.msg(
            "rules-also-linked",
            &args([("node", node), ("places", places)]),
        );

        html! {
            <span class={class::RULES_NOTICE} data-test="rule-also-linked" data-unmoved={also.unmoved.map(unmoved_name)}>
                <icon name="exclamation-triangle" class={classes!(class::RULES_NOTICE_ICON, class::WARNING)} aria-hidden="true" />
                {line}
                if let Some(remedy) = remedy {
                    {" "}
                    {self.l10n.text(remedy)}
                }
            </span>
        }
    }

    /// **Why a rule shown for one crossing is not making it**, where it is not.
    fn standing(&self, standing: Option<Standing>) -> Html {
        let (test, key) = match standing {
            Some(Standing::Disabled) => ("rule-crossing-off", "rules-crossing-off"),
            Some(Standing::TakenOver) => ("rule-crossing-taken", "rules-crossing-taken"),
            Some(Standing::Makes) | None => return Html::default(),
        };

        html! {
            <span class={class::RULES_NOTICE} data-test={test}>
                <icon name="bolt-slash" class={class::RULES_NOTICE_ICON} aria-hidden="true" />
                {self.l10n.text(key)}
            </span>
        }
    }

    /// What is wrong with the text, under the part of it that is wrong.
    fn problem(&self, text: &str, error: Option<&ParseRuleError>) -> Html {
        let Some(error) = error else {
            return Html::default();
        };

        if text.trim().is_empty() {
            return html! {
                <span class={class::RULES_HINT}>{self.l10n.text("rules-empty")}</span>
            };
        }

        html! {
            <>
                <pre class={class::RULES_MARKER} aria-hidden="true">{marker(text, error.span())}</pre>
                <span class={class::RULES_ERROR} data-test="rule-error">{error.to_string()}</span>
            </>
        }
    }

    /// The machine's ports a rule reaches as the graph stands.
    fn reached(&self, rule: &Rule, direction: Direction) -> BTreeSet<GlobalId> {
        let nodes = self.global.graph_nodes().borrow();
        let ports = self.global.graph_ports().borrow();
        let wanted = direction.opposite();

        ports
            .values()
            .filter(|port| port.direction == wanted)
            .filter(|port| {
                nodes
                    .get(&port.node)
                    .is_some_and(|node| rule.is_match(&port.matched(node)))
            })
            .map(|port| port.id)
            .collect()
    }

    /// The opened detail of one rule: the ports it reaches, each a press to
    /// narrow the rule by.
    fn matches(&self, ctx: &Context<Self>, id: RuleId, found: BTreeSet<GlobalId>) -> Html {
        let count = found.len();

        let inspector = (count > 0).then(|| {
            let on_add = ctx
                .link()
                .callback(move |(key, value)| Msg::AddCondition(id, key, value));

            html! {
                <Inspector only={Rc::new(found)} {on_add} />
            }
        });

        html! {
            <div class={classes!(stack(Gap::Tight), class::RULES_MATCHES)} data-test="rule-matches">
                <span class={class::RULES_MATCHES_HEADING}>
                    {self.l10n.msg("rules-matches", &args([("count", count)]))}
                    <Help text={self.l10n.text("rules-matches-hint")} />
                </span>
                if count == 0 {
                    <span class={class::EMPTY_NOTE} data-test="rule-no-matches">
                        {self.l10n.text("rules-matches-none")}
                    </span>
                } else {
                    {inspector}
                }
            </div>
        }
    }
}

/// Blank out everything but the span, so what is left lines up under the text
/// it is about. Its own inset matches the bordered field beside it -- that
/// field's padding plus the ring it wears -- rather than a spacing choice of
/// its own.
fn marker(text: &str, span: Span) -> String {
    let before = text.get(..span.start).unwrap_or("").chars().count();

    let width = text
        .get(span.range())
        .map(|s| s.chars().count())
        .unwrap_or(0)
        .max(1);

    let mut out = " ".repeat(before);
    out.extend(std::iter::repeat_n('~', width));
    out
}

/// The name e2e reads a notice's reason by.
fn unmoved_name(unmoved: api::Unmoved) -> &'static str {
    match unmoved {
        api::Unmoved::NotDevice => "not-device",
        api::Unmoved::Refuses => "refuses",
        api::Unmoved::Partial => "partial",
        api::Unmoved::LinkDirectly => "link-directly",
    }
}
