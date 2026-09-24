//! The window where a link is written: the rule that says what one channel of
//! one livemix port connects to, and the ports it currently reaches.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use api::{Direction, GlobalId, GraphLinkId, ParseRuleError, PortId, Rule, Span, Style};

use web_sys::HtmlInputElement;
use yew::prelude::*;

use crate::Global;
use crate::components::{
    BarHost, Channel, FilterBar, Inspector, RelatedItem, RelatedToolbar, SampleSource, Toggle,
    chip, midi_devices, nodes,
};
use crate::ctx::link_ctx;
use crate::l10n::{L10n, args};
use crate::state::{Change, GraphLink, Listener};
use crate::ui::{Help, OpenWindows, RulesFilter, WindowKind, direction_icon};

/// What one rule in this window *is*.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum RuleId {
    Link(GraphLinkId),
}

/// What one *section* of this window is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RuleTarget {
    Channel(PortId, u32),
}

pub(crate) enum Msg {
    SetL10n(L10n),
    SetOpenWindows(OpenWindows),
    Filter(RuleTarget),
    ClearFilter,
    AddCondition(RuleId, String, String),
    Changed,
    Edit(RuleId, String),
    Commit(RuleId),
    Revert(RuleId),
    SetEnabled(GraphLinkId, bool),
    Reapply(GraphLinkId),
    Remove(RuleId),
    Add(RuleTarget),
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
    l10n: L10n,
    _l10n_handle: Option<ContextHandle<L10n>>,
    open_windows: OpenWindows,
    _open_windows_handle: Option<ContextHandle<OpenWindows>>,
    drafts: BTreeMap<RuleId, String>,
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
                let filter = match target {
                    RuleTarget::Channel(port, _) => RulesFilter::port(port),
                };

                self.open_windows.show(WindowKind::Rules(filter));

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
            Msg::Reapply(id) => {
                self.global.reapply_graph_link(id);
                false
            }
            Msg::Remove(id) => {
                self.drafts.remove(&id);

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

        let only = match filter {
            RulesFilter::Link(id) => match graph_links.get(&id) {
                Some(_) => Some(BTreeSet::from([id])),
                None => Some(BTreeSet::new()),
            },
            RulesFilter::Device(node) => Some(self.catching(node, &graph_links)),
            RulesFilter::All | RulesFilter::Port(_) => None,
        };

        let on = only.as_ref().map(|only| {
            only.iter()
                .filter_map(|id| graph_links.get(id))
                .map(|gl| (gl.port, gl.channel))
                .collect::<BTreeSet<_>>()
        });

        let sections = ports
            .values()
            .filter(|p| match filter {
                RulesFilter::All => true,
                RulesFilter::Port(port) => p.id == port,
                RulesFilter::Link(_) | RulesFilter::Device(_) => on
                    .as_ref()
                    .is_some_and(|on| on.iter().any(|&(port, _)| port == p.id)),
            })
            .flat_map(|p| {
                let present = p.endpoint_count();

                let named = graph_links
                    .values()
                    .filter(|gl| gl.port == p.id)
                    .map(|gl| gl.channel as usize + 1)
                    .max()
                    .unwrap_or(0);

                (0..present.max(named)).map(move |channel| {
                    let label = if channel < present {
                        p.channel_label(channel)
                    } else {
                        p.absent_channel_label(channel)
                    };

                    (
                        p.id,
                        channel as u32,
                        label,
                        p.direction,
                        p.style,
                        channel < present,
                    )
                })
            })
            .filter(|&(port, channel, ..)| {
                on.as_ref().is_none_or(|on| on.contains(&(port, channel)))
            })
            .map(|(port, channel, label, direction, style, present)| {
                self.section(
                    ctx,
                    RuleTarget::Channel(port, channel),
                    &label,
                    direction,
                    style,
                    present,
                    &graph_links,
                    only.as_ref(),
                )
            })
            .collect::<Vec<_>>();

        let nothing = match only.is_some() {
            true => "rules-narrowed-none",
            false => "rules-no-port",
        };

        html! {
            <column class="rules-page">
                <RelatedToolbar
                    label={self.l10n.text("window-tools-label")}
                    host={ctx.props().menus.clone()}
                    items={ctx.props().tools.clone()}
                />
                {self.filter_bar(ctx)}
                if sections.is_empty() {
                    <p class="empty-page">{self.l10n.text(nothing)}</p>
                } else {
                    {for sections}
                }
            </column>
        }
    }
}

impl Rules {
    /// **What the window is narrowed to, and the one press that gives it back**,
    /// in the bar the routing window and the mixer narrow behind.
    fn filter_bar(&self, ctx: &Context<Self>) -> Option<Html> {
        let (label, name, style) = self.narrowed(ctx)?;

        let onclear = ctx.link().callback(|()| Msg::ClearFilter);

        Some(html! {
            <FilterBar
                label={self.l10n.text(label)}
                class="filter-bar"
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
            .filter(|(_, gl)| published.iter().any(|port| gl.rule.is_match(port)))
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
    ) -> Html {
        let RuleTarget::Channel(port, channel) = target;
        let midi = self
            .global
            .ports()
            .borrow()
            .get(&port)
            .is_some_and(|port| port.midi_enabled && channel as usize == port.kind.channels());

        let rows = graph_links
            .iter()
            .filter(|(_, gl)| gl.port == port && gl.channel == channel)
            .filter(|&(&id, _)| only.is_none_or(|only| only.contains(&id)))
            .map(|(&id, gl)| {
                self.rule_row(
                    ctx,
                    RuleId::Link(id),
                    &gl.rule,
                    gl.enabled,
                    gl.failed,
                    direction,
                )
            })
            .collect::<Vec<_>>();

        let onadd = ctx.link().callback(move |_: MouseEvent| Msg::Add(target));

        let onfilter = ctx.link().callback(move |()| Msg::Filter(target));

        let claimed = Rc::new(
            graph_links
                .values()
                .filter(|gl| gl.port == port && gl.channel == channel)
                .map(|gl| gl.rule.clone())
                .collect::<Vec<_>>(),
        );

        let arrow = direction_icon(direction);

        html! {
            <column class={classes!("rules-section", (!present).then_some("absent"))}>
                <row class="center">
                    <Channel
                        class="rules-port"
                        {style}
                        source={SampleSource::Port(port)}
                        channel={channel as usize}
                        {midi}
                        title={self.l10n.text("rules-filter-port")}
                        data_test="rules-filter"
                        onclick={onfilter}
                    >
                        <icon name={arrow} class="channel-glyph" />
                        <span>{label.to_owned()}</span>
                    </Channel>
                    <span class="rules-direction fill">
                        {self.l10n.text(match direction {
                            Direction::Input => "rules-direction-input",
                            Direction::Output => "rules-direction-output",
                        })}
                    </span>
                    if !present {
                        <span class="rules-absent" data-test="rules-absent">
                            {self.l10n.text("rules-channel-absent")}
                        </span>
                    }
                </row>
                if rows.is_empty() && present {
                    <span class="empty-note">{self.l10n.text("rules-none")}</span>
                } else {
                    {for rows}
                }
                if only.is_none() && present {
                    <row class="gap-sm">
                        <button
                            type="button"
                            class="rules-ghost fill"
                            title={self.l10n.text("rules-add-hint")}
                            data-test="rule-add"
                            onclick={onadd}
                        >
                            <icon name="plus" />
                        </button>
                        if midi {
                            <midi_devices::AddDevice
                                port={port}
                                channel={channel}
                                rules={claimed}
                                test="rule-hardware"
                            />
                        }
                    </row>
                }
            </column>
        }
    }

    /// One rule: the text of it, what is wrong with it if anything, and what it
    /// reaches right now.
    fn rule_row(
        &self,
        ctx: &Context<Self>,
        id: RuleId,
        rule: &Rule,
        enabled: bool,
        failed: bool,
        direction: Direction,
    ) -> Html {
        let stored = rule.to_string();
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

        let RuleId::Link(link) = id;
        let on = enabled;

        let switch = {
            let onenabled = ctx
                .link()
                .callback(move |_: MouseEvent| Msg::SetEnabled(link, !on));

            html! {
                <Toggle
                    class="toggle-bar quiet"
                    title={self.l10n.text("rules-enabled-hint")}
                    test="rule-enabled"
                    active={on}
                    pressed={on}
                    onclick={onenabled}
                >
                    <icon name="bolt" class="toggle-glyph" aria-hidden="true" />
                </Toggle>
            }
        };

        let reapply = html! {
            <button
                class="btn quiet"
                title={self.l10n.text("rules-reapply-hint")}
                data-test="rule-reapply"
                onclick={ctx.link().callback(move |_: MouseEvent| Msg::Reapply(link))}
            >
                <icon name="arrow-path" />
            </button>
        };

        html! {
            <column class="rules-rule" key={link.to_string()}>
                <row class="center">
                    <input
                        class={classes!("input-text", "input-rule", "soft-field", parsed.is_err().then_some("invalid"))}
                        type="text"
                        spellcheck="false"
                        autocapitalize="off"
                        autocomplete="off"
                        value={text.clone()}
                        data-test="rule-input"
                        {oninput}
                        {onblur}
                        {onkeydown} />
                    {switch}

                    {reapply}

                    <button
                        class="btn btn-danger quiet"
                        title={self.l10n.text("rules-remove-hint")}
                        data-test="rule-remove"
                        onclick={ctx.link().callback(move |_: MouseEvent| Msg::Remove(id))}
                    >
                        <icon name="trash" />
                    </button>
                </row>
                {self.problem(&text, parsed.as_ref().err())}
                {self.matches(ctx, id, parsed.as_ref().ok(), direction)}

                if enabled && failed {
                    <span class="form-mistake" data-test="rule-failed">
                        {self.l10n.text("rules-link-failed")}
                    </span>
                }

                if !enabled {
                    <span class="form-hint">{self.l10n.text("rules-disabled")}</span>
                }
            </column>
        }
    }

    /// What is wrong with the text, under the part of it that is wrong.
    fn problem(&self, text: &str, error: Option<&ParseRuleError>) -> Html {
        let Some(error) = error else {
            return Html::default();
        };

        if text.trim().is_empty() {
            return html! {
                <span class="form-hint">{self.l10n.text("rules-empty")}</span>
            };
        }

        html! {
            <>
                <pre class="rules-marker" aria-hidden="true">{marker(text, error.span())}</pre>
                <span class="rules-error" data-test="rule-error">{error.to_string()}</span>
            </>
        }
    }

    /// What the rule reaches in the graph as it stands.
    fn matches(
        &self,
        ctx: &Context<Self>,
        id: RuleId,
        rule: Option<&Rule>,
        direction: Direction,
    ) -> Html {
        let Some(rule) = rule else {
            return Html::default();
        };

        let nodes = self.global.graph_nodes().borrow();
        let ports = self.global.graph_ports().borrow();
        let wanted = direction.opposite();

        let mut found = BTreeSet::new();

        for port in ports.values() {
            if port.direction != wanted {
                continue;
            }

            let Some(node) = nodes.get(&port.node) else {
                continue;
            };

            if rule.is_match(&port.matched(node)) {
                found.insert(port.id);
            }
        }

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
            <column class="rules-matches">
                <span class="rules-matches-heading">
                    {self.l10n.msg("rules-matches", &args([("count", count)]))}
                    <Help text={self.l10n.text("rules-matches-hint")} />
                </span>
                if count == 0 {
                    <span class="empty-note" data-test="rule-no-matches">
                        {self.l10n.text("rules-matches-none")}
                    </span>
                } else {
                    {inspector}
                }
            </column>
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
