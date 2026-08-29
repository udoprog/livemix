//! The window where a link is written: the rule that says what one channel of
//! one livemix port connects to, and the ports it currently reaches.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use api::{Direction, GlobalId, GraphLinkId, ParseRuleError, PortId, Rule, Span, Style};
use wasm_bindgen::UnwrapThrowExt;
use web_sys::HtmlInputElement;
use yew::prelude::*;

use crate::Global;
use crate::components::midi_devices;
use crate::components::{Channel, Inspector, Note, SampleSource};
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
}

pub(crate) struct Rules {
    global: Global,
    _global_handle: ContextHandle<Global>,
    _ports: Listener<Change<PortId>>,
    _graph: Listener<()>,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
    open_windows: OpenWindows,
    _open_windows_handle: ContextHandle<OpenWindows>,
    drafts: BTreeMap<RuleId, String>,
}

impl Component for Rules {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = ctx
            .link()
            .context::<Global>(Callback::noop())
            .expect_throw("missing global");

        let _ports = global.on_ports(ctx.link().callback(|_| Msg::Changed));
        let _graph = global.on_graph(ctx.link().callback(|()| Msg::Changed));

        let (l10n, _l10n_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetL10n))
            .expect_throw("missing l10n");

        let (open_windows, _open_windows_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetOpenWindows))
            .expect_throw("missing open windows");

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
                // The same panel showing less rather than a second one beside
                // it, which is the same act as narrowing a links window to one
                // strip and is said by the same call: there is one rules window,
                // so asking to see part of what it is about navigates it.
                let filter = match target {
                    RuleTarget::Channel(port, _) => RulesFilter::port(port),
                };

                self.open_windows.show(WindowKind::Rules(filter));

                false
            }
            Msg::AddCondition(id, key, value) => {
                // Built as a *rule* and then written out, rather than by
                // appending ` and …` to the text: the language is what a tree is
                // written as, so the tree is what is changed and the field is
                // told what it now says. Quoting, precedence and the flattening
                // of a run of `and` all come out of that for nothing, where a
                // string append would have to get each of them right, and would
                // get `a or b` wrong on the first press.
                let Some(current) = self.current_rule(id) else {
                    return false;
                };

                let narrowed = Rule::all([current, Rule::equals(key, value)]);

                self.drafts.remove(&id);
                self.set_rule(id, narrowed);
                true
            }
            Msg::Changed => {
                // Let go of a draft once the link is showing what it says, so a
                // rule edited from another browser is not held off the screen by
                // a field somebody typed into and left.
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
                // Redrawn, unlike the name fields elsewhere: what is under the
                // field is an answer to what is *in* it, and an error and a
                // match list that lagged a keystroke behind would be worse than
                // none. The field itself is given its value back unchanged, so
                // the caret stays where it is.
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
            // Nothing is drawn differently for it: what changes is out in the
            // graph, and the match list under the rule already says what is
            // wired once the server has answered.
            Msg::Reapply(id) => {
                self.global.reapply_graph_link(id);
                false
            }
            Msg::Remove(id) => {
                self.drafts.remove(&id);

                match id {
                    RuleId::Link(id) => {
                        // A window showing one rule has nothing left to show the
                        // moment that rule is deleted, so it widens to the port
                        // the rule was on. Read before the removal, since
                        // afterwards there is nothing left to ask which port
                        // that was.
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
                    } // Retired, not deleted: a mapping names its device by the
                      // identifier its row is keyed by, so dropping the row orphans
                      // every mapping learned against it. Marking lives behind one call
                      // rather than at each caller.
                }

                true
            }
            Msg::Add(target) => {
                // Matching nothing, so that adding one connects nothing until
                // it has been written. The alternative, starting from a rule
                // that matches everything, would patch the whole graph into a
                // channel the moment the button was pressed — and, on a control
                // device, would name every keyboard on the machine at once.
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

        // **Which rules the window is narrowed to, where it is narrowed to any.**
        // One rule named outright, or every rule that catches one device — which
        // is a set, since a device is reached by rules written on any number of
        // this desk's ports. Asked of the model rather than carried in the
        // filter: a rule lives on a channel of a port, and which channel that is
        // is the model's answer rather than the press's. A rule deleted from
        // this window widens it (see `Msg::Remove`), so what is left here was
        // deleted from somewhere else.
        let only = match filter {
            RulesFilter::Link(id) => match graph_links.get(&id) {
                Some(_) => Some(BTreeSet::from([id])),
                None => {
                    return html! {
                        <p class="config-empty">{self.l10n.text("rules-no-port")}</p>
                    };
                }
            },
            RulesFilter::Device(node) => Some(self.catching(node, &graph_links)),
            RulesFilter::All | RulesFilter::Port(_) => None,
        };

        // The channels those rules stand on, which is what a narrowed window
        // draws a section for.
        let on = only.as_ref().map(|only| {
            only.iter()
                .filter_map(|id| graph_links.get(id))
                .map(|gl| (gl.port, gl.channel))
                .collect::<BTreeSet<_>>()
        });

        // One section per channel of every port in scope, whether or not it has
        // any rules: a channel with none is exactly where one is most likely to
        // be wanted, and a section that appeared only once something was in it
        // would be a channel with nowhere to press Add.
        let sections = ports
            .values()
            .filter(|p| match filter {
                RulesFilter::All => true,
                RulesFilter::Port(port) => p.id == port,
                // One rule is one channel of one port, so the port's other
                // channels are no more part of what was asked for than another
                // port's are — and a device answers the same way, over as many
                // ports as its rules were written on.
                RulesFilter::Link(_) | RulesFilter::Device(_) => on
                    .as_ref()
                    .is_some_and(|on| on.iter().any(|&(port, _)| port == p.id)),
            })
            .flat_map(|p| {
                // Past the port's own width, as far as its rules reach: narrowing a
                // port keeps the rules for the channels it lost, and at the current
                // width those would be drawn nowhere while still stored.
                let present = p.channels().len();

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

        // Filtered to a port that is no longer there, or open before there are
        // any ports at all. Says which press fills it rather than drawing an
        // empty page, exactly as the edit window does.
        if sections.is_empty() {
            return html! {
                <p class="config-empty">{self.l10n.text("rules-no-port")}</p>
            };
        }

        html! {
            <div class="rows rules-page">
                <Note
                    text={self.l10n.text("rules-hint")}
                    detail={self.l10n.text("rules-hint-detail")}
                />
                {for sections}
            </div>
        }
    }
}

impl Rules {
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
    ///
    /// Read rather than recorded, which is the whole of what "references it"
    /// can mean here: a rule is a set of conditions over what a port publishes,
    /// so nothing in one names a device except by matching it. The same reading
    /// `Rules::matches` does for one rule, asked of every rule against one
    /// device's ports — so a rule catching the device by its node name and one
    /// catching it by a property nobody thought of are both found.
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
    // Every argument is one axis of the grid or one thing drawn against it.
    // A struct would be the same list named twice, on a function with one
    // caller.
    #[allow(clippy::too_many_arguments)]
    fn section(
        &self,
        ctx: &Context<Self>,
        target: RuleTarget,
        label: &str,
        direction: Direction,
        style: Style,
        // Whether the port still has this channel; see the caller.
        present: bool,
        graph_links: &BTreeMap<GraphLinkId, GraphLink>,
        only: Option<&BTreeSet<GraphLinkId>>,
    ) -> Html {
        let RuleTarget::Channel(port, channel) = target;

        let rows = graph_links
            .iter()
            .filter(|(_, gl)| gl.port == port && gl.channel == channel)
            .filter(|&(&id, _)| only.is_none_or(|only| only.contains(&id)))
            .map(|(&id, gl)| self.rule_row(ctx, RuleId::Link(id), &gl.rule, gl.enabled, direction))
            .collect::<Vec<_>>();

        let onadd = ctx.link().callback(move |_: MouseEvent| Msg::Add(target));

        let onfilter = ctx.link().callback(move |()| Msg::Filter(target));

        // What this channel already looks for, so the hardware menu beside Add
        // does not offer a device that is patched here already.
        let claimed = Rc::new(
            graph_links
                .values()
                .filter(|gl| gl.port == port && gl.channel == channel)
                .map(|gl| gl.rule.clone())
                .collect::<Vec<_>>(),
        );

        // The channel is drawn as the strip draws it, which strip a rule is on being
        // the first thing to know. The arrow is the one that side of the desk is
        // drawn by everywhere, with the direction in words beside it: a rule on
        // an input reaches graph outputs.
        let arrow = direction_icon(direction);

        html! {
            <div class={classes!("rows", "rules-section", (!present).then_some("absent"))}>
                <div class="columns columns-center">
                    <Channel
                        class="rules-port"
                        {style}
                        source={SampleSource::Port(port)}
                        channel={channel as usize}
                        title={self.l10n.text("rules-filter-port")}
                        data_test="rules-filter"
                        onclick={onfilter}
                    >
                        <span class={classes!("icon", arrow)} />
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

                    if only.is_none() && present {
                        <midi_devices::AddDevice
                            port={port}
                            channel={channel}
                            rules={claimed.clone()}
                            test="rule-hardware"
                        />
                        <button
                            class="btn btn-primary"
                            title={self.l10n.text("rules-add-hint")}
                            data-test="rule-add"
                            onclick={onadd}
                        >
                            <span class="icon plus" />
                            <span>{self.l10n.text("rules-add")}</span>
                        </button>
                    }
                </div>
                if rows.is_empty() && present {
                    <span class="form-hint">{self.l10n.text("rules-none")}</span>
                } else {
                    {for rows}
                }
            </div>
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
        direction: Direction,
    ) -> Html {
        // The draft while there is one, what the rule says otherwise; but
        // always a value, never an absent one, or a redraw arriving mid-word
        // wipes the field. See `components::config`, where the same holds.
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
                // A field being escaped out of goes back to what the link says,
                // which is the only way back once a rule has been typed over.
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
                <button
                    class={classes!("btn", on.then_some("btn-primary"))}
                    title={self.l10n.text("rules-enabled-hint")}
                    data-test="rule-enabled"
                    onclick={onenabled}
                >
                    <span class="icon bolt" />
                </button>
            }
        };

        let reapply = html! {
            <button
                class="btn"
                title={self.l10n.text("rules-reapply-hint")}
                data-test="rule-reapply"
                onclick={ctx.link().callback(move |_: MouseEvent| Msg::Reapply(link))}
            >
                <span class="icon arrow-path" />
            </button>
        };

        html! {
            <div class="rows rules-rule">
                <div class="columns columns-center">
                    <input
                        class={classes!("input-text", "input-rule", parsed.is_err().then_some("invalid"))}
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
                        class="btn btn-danger"
                        title={self.l10n.text("rules-remove-hint")}
                        data-test="rule-remove"
                        onclick={ctx.link().callback(move |_: MouseEvent| Msg::Remove(id))}
                    >
                        <span class="icon trash" />
                    </button>
                </div>
                {self.problem(&text, parsed.as_ref().err())}
                {self.matches(ctx, id, parsed.as_ref().ok(), direction)}

                if !enabled {
                    <span class="form-hint">{self.l10n.text("rules-disabled")}</span>
                }
            </div>
        }
    }

    /// What is wrong with the text, under the part of it that is wrong.
    fn problem(&self, text: &str, error: Option<&ParseRuleError>) -> Html {
        let Some(error) = error else {
            return Html::default();
        };

        // An empty field is a rule that has not been written yet rather than a
        // mistake, so it says what to do instead of what is wrong.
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

        // The inspector itself, narrowed to what this rule matched. The same
        // component the window is, so a property read here is the property read
        // there, and handed a callback, which is what puts a button beside
        // every one of them.
        let inspector = (count > 0).then(|| {
            let on_add = ctx
                .link()
                .callback(move |(key, value)| Msg::AddCondition(id, key, value));

            html! {
                <Inspector only={Rc::new(found)} opened={true} {on_add} />
            }
        });

        html! {
            <div class="rows rules-matches">
                <span class="rules-matches-heading">
                    {self.l10n.msg("rules-matches", &args([("count", count)]))}
                    <Help text={self.l10n.text("rules-matches-hint")} />
                </span>
                if count == 0 {
                    <span class="form-hint" data-test="rule-no-matches">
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
/// it is about.
fn marker(text: &str, span: Span) -> String {
    let before = text.get(..span.start).unwrap_or("").chars().count();

    // An error at the end of the input covers nothing, and a marker of no
    // width points at nothing: one caret says "here" where a run of them says
    // "this bit".
    let width = text
        .get(span.range())
        .map(|s| s.chars().count())
        .unwrap_or(0)
        .max(1);

    let mut out = " ".repeat(before);
    out.extend(std::iter::repeat_n('~', width));
    out
}
