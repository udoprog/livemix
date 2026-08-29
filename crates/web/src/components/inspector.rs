//! What the graph says about itself: every node livemix can see, the ports that
//! belong to it, and the whole property set each of them published.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use api::{Color, Direction, GlobalId, GraphNode, GraphPort, PortId, Rule};
use wasm_bindgen::UnwrapThrowExt;
use web_sys::{Element, HtmlInputElement};
use yew::prelude::*;

use crate::Global;
use crate::components::{Note, Swatch, Switch};
use crate::l10n::{L10n, args};
use crate::state::Listener;
use crate::ui::{ContextMenu, Help, Inspecting, OpenWindows, WindowKind};

pub(crate) enum Msg {
    SetL10n(L10n),
    Changed,
    Toggle(GlobalId),
    Add(String, String),
    SetBookkeeping(bool),
    Filter(String),
    Pick(Option<Picking>),
    Attach(PortId, u32),
    Whole(GlobalId),
    SetOpenWindows(OpenWindows),
}

/// Which face of the menu that gives a rule to a channel is up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Picking {
    Strip,
    Side(PortId),
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    #[prop_or_default]
    pub(crate) aim: Option<(Inspecting, u64)>,
    #[prop_or_default]
    pub(crate) toggled: Rc<BTreeSet<GlobalId>>,
    #[prop_or_default]
    pub(crate) ontoggle: Callback<Rc<BTreeSet<GlobalId>>>,
    #[prop_or_default]
    pub(crate) only: Option<Rc<BTreeSet<GlobalId>>>,
    #[prop_or_default]
    pub(crate) opened: bool,
    #[prop_or_default]
    pub(crate) on_add: Option<Callback<(String, String)>>,
}

pub(crate) struct Inspector {
    global: Global,
    _global_handle: ContextHandle<Global>,
    _graph: Listener<()>,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
    open_windows: OpenWindows,
    _open_windows_handle: ContextHandle<OpenWindows>,
    toggled: BTreeSet<GlobalId>,
    revealed: NodeRef,
    scroll: bool,
    bookkeeping: bool,
    filter: String,
    rule: Option<Rule>,
    picking: Option<Picking>,
    wire: NodeRef,
    wired: Option<(PortId, u32)>,
}

/// The properties that say *which* object this is to PipeWire, rather than
/// anything about what it is.
const BOOKKEEPING: [&str; 6] = [
    "object.serial",
    "object.path",
    "factory.id",
    "client.id",
    "node.id",
    "port.id",
];

/// Whether a property only identifies its object; see [`BOOKKEEPING`].
fn identifies(key: &str) -> bool {
    BOOKKEEPING.contains(&key)
}

impl Component for Inspector {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = ctx
            .link()
            .context::<Global>(Callback::noop())
            .expect_throw("missing global");

        let _graph = global.on_graph(ctx.link().callback(|()| Msg::Changed));

        let (l10n, _l10n_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetL10n))
            .expect_throw("missing l10n");

        let (open_windows, _open_windows_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetOpenWindows))
            .expect_throw("missing open windows");

        let mut this = Self {
            global,
            _global_handle,
            _graph,
            l10n,
            _l10n_handle,
            open_windows,
            _open_windows_handle,
            toggled: (*ctx.props().toggled).clone(),
            revealed: NodeRef::default(),
            scroll: false,
            bookkeeping: false,
            filter: String::new(),
            rule: None,
            picking: None,
            wire: NodeRef::default(),
            wired: None,
        };

        // A window opened *by* a press that named something starts with it
        // open, rather than one press away from it.
        this.aim(ctx);
        this
    }

    fn changed(&mut self, ctx: &Context<Self>, old: &Self::Properties) -> bool {
        if ctx.props().aim != old.aim {
            self.aim(ctx);
        }

        // The layout is the session's, so this moves when another screen looking
        // through it opens a row, and when this window is rebuilt from a stored
        // arrangement. Adopted rather than reported back: it is already what is
        // recorded.
        if ctx.props().toggled != old.toggled {
            self.toggled = (*ctx.props().toggled).clone();
        }

        true
    }

    fn rendered(&mut self, _: &Context<Self>, _: bool) {
        if !self.scroll {
            return;
        }

        self.scroll = false;

        // To the top of the view rather than merely inside it: what was pressed
        // was a name in another window, and what is wanted is that row and
        // everything it just opened underneath it.
        if let Some(element) = self.revealed.cast::<Element>() {
            element.scroll_into_view();
        }
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
            Msg::Changed => true,
            Msg::Toggle(id) => {
                if !self.toggled.remove(&id) {
                    self.toggled.insert(id);
                }

                self.report(ctx);
                true
            }
            Msg::Add(key, value) => {
                if let Some(on_add) = &ctx.props().on_add {
                    on_add.emit((key, value));
                }

                false
            }
            Msg::SetBookkeeping(bookkeeping) => {
                if self.bookkeeping == bookkeeping {
                    return false;
                }

                self.bookkeeping = bookkeeping;
                true
            }
            Msg::Filter(text) => {
                // An empty field is no rule at all rather than a rule matching
                // everything, which is the same answer here and a different one
                // for the press beside it: there is nothing to give a channel.
                if text.is_empty() {
                    self.rule = None;
                } else if let Ok(rule) = Rule::parse(&text) {
                    self.rule = Some(rule);
                }

                self.filter = text;

                // A tick beside a channel says *that rule went there*, so it is
                // gone the moment the rule is not that rule any more.
                self.wired = None;
                true
            }
            Msg::Pick(picking) => {
                if self.picking == picking {
                    return false;
                }

                self.picking = picking;

                if picking.is_none() {
                    self.wired = None;
                }

                true
            }
            Msg::Attach(port, channel) => {
                let Some(rule) = self.rule.clone() else {
                    return false;
                };

                // The very request the patchbay's own press sends, so a rule
                // written here and a link adopted there are one row on the
                // server and one reconciler settles both.
                self.global.add_graph_link(port, channel, rule);
                self.wired = Some((port, channel));
                true
            }
            Msg::Whole(id) => {
                self.open_windows.inspect(id);
                false
            }
            Msg::SetOpenWindows(open_windows) => {
                self.open_windows = open_windows;
                false
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let nodes = self.global.graph_nodes().borrow();
        let ports = self.global.graph_ports().borrow();

        // Narrowed to the ports asked for, and to the nodes that own one of
        // them. A node with nothing in scope is not drawn at all: an empty
        // device in a list of what a rule matched would read as a match.
        //
        // **A node with no ports at all is still a node**, and the window draws
        // it (`inspector-no-ports`) — so nothing is narrowed until something is
        // narrowing. What a rule can reach is a *port*, since that is what a
        // link is made to and what `matched` reads the node's own properties
        // through, so a device publishing none is one no rule catches.
        let scoped = |node: &GraphNode| {
            if ctx.props().only.is_none() && self.rule.is_none() {
                return true;
            }

            ports
                .values()
                .any(|port| port.node == node.id && self.in_scope(ctx, node, port))
        };

        // By what the node is called rather than by id, which is the order the
        // daemon happened to build the graph in. Two nodes can be called the
        // same thing, so the id breaks the tie and also puts them side by side,
        // which is exactly where you want them when working out what tells them
        // apart.
        let mut listed = nodes
            .values()
            .filter(|node| scoped(node))
            .collect::<Vec<_>>();
        listed.sort_by_key(|node| (node.label(), node.id.get()));

        if listed.is_empty() {
            // Only the window says so. Embedded, the surface around it has
            // already said that a rule matched nothing, and saying it twice in
            // two voices is worse than once.
            if ctx.props().only.is_some() {
                return Html::default();
            }
        }

        // **Which nothing this is.** An empty graph and a rule that caught none
        // of it are two different answers, and the second one is about something
        // the reader has just typed: told "nothing is in the graph yet" with
        // four devices a keystroke away, they would go looking for the fault
        // anywhere but in the field.
        let rows = if listed.is_empty() {
            let empty = if self.rule.is_some() {
                "inspector-filter-none"
            } else {
                "inspector-empty"
            };

            html! { <p class="config-empty">{self.l10n.text(empty)}</p> }
        } else {
            listed
                .into_iter()
                .map(|node| self.node(ctx, node, &ports))
                .collect::<Html>()
        };

        // Embedded, it is part of what is around it: no page padding and no
        // explanation, because the rule above it is the explanation.
        if ctx.props().only.is_some() {
            return html! { <div class="data-table">{rows}</div> };
        }

        // The one thing the window offers about *itself*: whether the keys that
        // only identify an object to PipeWire are on show. A switch, because it
        // is on or off; see `components::Switch`.
        let ontoggle = ctx.link().callback(Msg::SetBookkeeping);

        html! {
            <div class="rows inspector-page">
                <Note
                    text={self.l10n.text("inspector-hint")}
                    detail={self.l10n.text("inspector-hint-detail")}
                />

                {self.filter_row(ctx)}

                <div class="form-field">
                    <label class="form-label">
                        {self.l10n.text("inspector-bookkeeping")}
                        <Help text={self.l10n.text("inspector-bookkeeping-hint")} />
                    </label>
                    <Switch
                        on={self.bookkeeping}
                        onchange={ontoggle}
                        test="inspector-bookkeeping"
                    />
                </div>

                <div class="data-table">{rows}</div>
            </div>
        }
    }
}

impl Inspector {
    /// The field that narrows the list, and what stands beside it.
    fn filter_row(&self, ctx: &Context<Self>) -> Html {
        let oninput = ctx.link().callback(|e: InputEvent| {
            let input: HtmlInputElement = e.target_unchecked_into();
            Msg::Filter(input.value())
        });

        // A field holding something that does not parse says so, exactly as the
        // rules window's does. Empty is not an error: it is the ordinary state
        // of a window nobody is narrowing.
        let invalid = !self.filter.is_empty() && Rule::parse(&self.filter).is_err();

        // **Joined to the field, because it is about what is in it.** A rule
        // tried against every node on the machine at once and found to catch the
        // right ones is a rule somebody wants to keep, and what keeping one
        // means is putting it on a channel — so the press is here rather than
        // in a rules window aimed at a port chosen before the rule was written.
        //
        // Inert rather than absent while there is no rule, which is
        // `ColorInput`'s rule and the lane menu's: a control that comes and goes
        // as a field is typed into is a row that reflows under the pointer. What
        // counts as no rule is an *empty* field — text that does not parse
        // leaves the last rule that did standing, which is what the list is
        // showing.
        let armed = self.rule.is_some();

        let onwire = ctx
            .link()
            .callback(|_: MouseEvent| Msg::Pick(Some(Picking::Strip)));

        html! {
            <>
                <div class="form-field">
                    <label class="form-label">
                        {self.l10n.text("inspector-filter")}
                        <Help text={self.l10n.text("inspector-filter-hint")} />
                    </label>

                    <div class="segmented">
                        <input
                            class={classes!("input-text", "input-rule", invalid.then_some("invalid"))}
                            type="text"
                            spellcheck="false"
                            autocapitalize="off"
                            autocomplete="off"
                            value={self.filter.clone()}
                            placeholder={self.l10n.text("inspector-filter-placeholder")}
                            data-test="inspector-filter"
                            {oninput} />

                        <button
                            ref={self.wire.clone()}
                            type="button"
                            class="btn"
                            disabled={!armed}
                            title={self.l10n.text("inspector-wire")}
                            data-test="inspector-wire"
                            onclick={onwire}
                        >
                            <span class="icon link" />
                        </button>
                    </div>
                </div>

                {self.wire_menu(ctx)}
            </>
        }
    }

    /// The menu that gives the rule in the field to a channel.
    fn wire_menu(&self, ctx: &Context<Self>) -> Html {
        let Some(picking) = self.picking else {
            return Html::default();
        };

        // Nothing to hand over is nothing to ask about. It cannot normally
        // happen — the press that opens this is inert without a rule — but the
        // field is still live behind the menu, and emptying it while one is up
        // would otherwise leave a menu whose every row does nothing.
        if self.rule.is_none() {
            return Html::default();
        }

        let link = ctx.link();
        let ports = self.global.ports().borrow();

        let body = match picking {
            Picking::Strip => {
                // Both directions, each under its own heading. Which of them a
                // rule belongs on is the rule's own answer — a livemix input is
                // wired from the graph's outputs — and a list that guessed would
                // be hiding half the desk on the strength of a rule naming
                // something that is not plugged in, which is the case a rule is
                // *for*.
                //
                // Headed in the mixer's own words: a second key spelling
                // *Inputs* is a second key that can be translated differently.
                let side = |direction: Direction, heading: &'static str| -> Html {
                    let rows = ports
                        .values()
                        .filter(|port| port.direction == direction)
                        .map(|port| {
                            let (id, channels) = (port.id, port.kind.channels());

                            // A mono port is the whole of itself, so its row
                            // writes rather than opening a face.
                            let onclick = link.callback(move |_: MouseEvent| {
                                if channels > 1 {
                                    Msg::Pick(Some(Picking::Side(id)))
                                } else {
                                    Msg::Attach(id, 0)
                                }
                            });

                            let swatch = (port.style.color != Color::EMPTY).then(|| {
                                html! {
                                    <Swatch
                                        color={port.style.color}
                                        label={port.name.clone()} />
                                }
                            });

                            // A tick where this is where the rule went, and a
                            // chevron where there is a side still to pick.
                            let mark = if self.wired == Some((id, 0)) {
                                html! { <span class="icon check" /> }
                            } else if channels > 1 {
                                html! { <span class="icon chevron-right" /> }
                            } else {
                                Html::default()
                            };

                            html! {
                                <button
                                    key={id.to_string()}
                                    type="button"
                                    class="menu-item"
                                    data-test="inspector-wire-strip"
                                    {onclick}
                                >
                                    {swatch}
                                    <span class="fill">{port.name.clone()}</span>
                                    {mark}
                                </button>
                            }
                        })
                        .collect::<Html>();

                    html! {
                        <>
                            <menu-label>{self.l10n.text(heading)}</menu-label>
                            <menu-group>{rows}</menu-group>
                        </>
                    }
                };

                html! {
                    <>
                        {side(Direction::Input, "mix-group-inputs")}
                        {side(Direction::Output, "mix-group-outputs")}
                    </>
                }
            }
            Picking::Side(id) => {
                let Some(port) = ports.get(&id) else {
                    return Html::default();
                };

                let sides = port
                    .channels()
                    .map(|channel| {
                        let channel = channel as u32;

                        let onclick = link.callback(move |_: MouseEvent| Msg::Attach(id, channel));

                        let mark = (self.wired == Some((id, channel)))
                            .then(|| html! { <span class="icon check" /> });

                        html! {
                            <button
                                key={channel}
                                type="button"
                                class="menu-item"
                                data-test="inspector-wire-side"
                                {onclick}
                            >
                                <span class="fill">
                                    {port.channel_side(channel as usize)}
                                </span>
                                {mark}
                            </button>
                        }
                    })
                    .collect::<Html>();

                html! {
                    <>
                        <menu-group>
                            <button
                                type="button"
                                class="menu-item"
                                title={self.l10n.text("inspector-wire-back")}
                                data-test="inspector-wire-back"
                                onclick={link.callback(|_: MouseEvent| {
                                    Msg::Pick(Some(Picking::Strip))
                                })}
                            >
                                <span class="icon arrow-left" />
                                <span class="fill">{self.l10n.text("windows-back")}</span>
                            </button>
                        </menu-group>

                        <separator />

                        <menu-group>{sides}</menu-group>
                    </>
                }
            }
        };

        // A noun phrase naming the question, which is how every other picker
        // here is headed ("Which channel this track records"). Deliberately no
        // `label`: that draws a *subject* with a question mark after it, and the
        // subject of this one is the rule, which would then read as the thing
        // being wired *to*. It is in the field this menu was opened from, a
        // finger's width away.
        let prompt = match picking {
            Picking::Strip => self.l10n.text("inspector-wire-prompt"),
            Picking::Side(id) => AttrValue::from(self.l10n.msg(
                "inspector-wire-side",
                &args([(
                    "name",
                    ports.get(&id).map(|p| p.name.clone()).unwrap_or_default(),
                )]),
            )),
        };

        html! {
            <ContextMenu
                icon="link"
                {prompt}
                help={self.l10n.text("inspector-wire-hint")}
                anchor={self.wire.clone()}
                on_close={link.callback(|()| Msg::Pick(None))}
            >
                {body}
            </ContextMenu>
        }
    }

    /// Whether one port is drawn, and by implication whether the node that owns
    /// it is.
    fn in_scope(&self, ctx: &Context<Self>, node: &GraphNode, port: &GraphPort) -> bool {
        if let Some(only) = &ctx.props().only
            && !only.contains(&port.id)
        {
            return false;
        }

        match &self.rule {
            Some(rule) => rule.is_match(&port.matched(node)),
            None => true,
        }
    }

    /// Whether one row is on show.
    fn is_open(&self, ctx: &Context<Self>, id: GlobalId) -> bool {
        ctx.props().opened != self.toggled.contains(&id)
    }

    /// Put one row on show, or take it off, whichever way it starts.
    fn set_open(&mut self, ctx: &Context<Self>, id: GlobalId, open: bool) {
        if ctx.props().opened == open {
            self.toggled.remove(&id);
        } else {
            self.toggled.insert(id);
        }

        self.report(ctx);
    }

    /// Say what is open now.
    fn report(&self, ctx: &Context<Self>) {
        ctx.props().ontoggle.emit(Rc::new(self.toggled.clone()));
    }

    /// A table of properties carries an action column exactly when there is an
    /// action to put in it.
    fn table_class(&self, ctx: &Context<Self>) -> Classes {
        classes!(
            "data-table",
            ctx.props().on_add.is_some().then_some("actionable")
        )
    }

    /// A property set as rows of the table it is placed in.
    fn properties(&self, ctx: &Context<Self>, props: &api::Props) -> Html {
        // **What is left once the bookkeeping is out of the way**, which is what
        // the emptiness below is asked about: an object whose every property
        // identifies it and says nothing else is one this window has nothing to
        // show, and drawing the heading over an empty table would be worse than
        // saying so.
        // **Everything, where a property is being *picked*.** Embedded in the
        // rules window this list is what a rule matched, narrowed to a handful
        // of ports, and it is the one place a property is pressed to become a
        // condition — `object.path` among them, which is a perfectly good thing
        // to write a rule against. Hiding a key where it is chosen from would be
        // hiding it for good, since the switch that brings it back is on the
        // window and the window is not what is on screen.
        let hiding = ctx.props().only.is_none() && !self.bookkeeping;

        let shown = props
            .iter()
            .filter(|(key, _)| !hiding || !identifies(key))
            .collect::<Vec<_>>();

        if shown.is_empty() {
            return html! { <span class="data-empty">{"-"}</span> };
        }

        shown
            .into_iter()
            .map(|(key, value)| {
                let add = ctx.props().on_add.is_some().then(|| {
                    let (key, value) = (key.clone(), value.clone());

                    let onclick = ctx
                        .link()
                        .callback(move |_: MouseEvent| Msg::Add(key.clone(), value.clone()));

                    html! {
                        <button
                            class="data-action"
                            title={self.l10n.text("inspector-add-condition")}
                            data-test="add-condition"
                            {onclick}
                        >
                            <span class="icon plus" />
                        </button>
                    }
                });

                html! {
                    <div class="data-row" key={key.clone()}>
                        <span class="data-key">{key.clone()}</span>
                        <span class="data-value">{value.clone()}</span>
                        {add}
                    </div>
                }
            })
            .collect()
    }

    /// Which object a press elsewhere asked to be taken to, if that is what it
    /// asked for.
    fn revealing(&self, ctx: &Context<Self>) -> Option<GlobalId> {
        match ctx.props().aim.as_ref()? {
            (Inspecting::Object(id), _) => Some(*id),
            (Inspecting::Rule(_), _) => None,
        }
    }

    /// Do what a press elsewhere asked: open one object and everything above it,
    /// or narrow the list to what a rule catches.
    fn aim(&mut self, ctx: &Context<Self>) {
        let Some((aim, _)) = ctx.props().aim.clone() else {
            return;
        };

        let id = match aim {
            Inspecting::Object(id) => id,
            Inspecting::Rule(rule) => {
                self.rule = Rule::parse(&rule).ok();
                self.filter = rule.to_string();
                self.wired = None;
                self.scroll = false;
                return;
            }
        };

        self.filter = String::new();
        self.rule = None;
        self.wired = None;

        self.set_open(ctx, id, true);

        let node = self.global.graph_ports().borrow().get(&id).map(|p| p.node);

        if let Some(node) = node {
            self.set_open(ctx, node, true);
        }

        self.scroll = true;
    }

    /// One node: a row that opens onto its properties and its ports.
    fn node(
        &self,
        ctx: &Context<Self>,
        node: &GraphNode,
        ports: &BTreeMap<GlobalId, GraphPort>,
    ) -> Html {
        let id = node.id;
        let open = self.is_open(ctx, id);

        // Its own ports, in the order the node published them, which is the
        // order a device numbers its channels in, and only those in scope.
        let owned = ports
            .values()
            .filter(|port| port.node == id)
            .filter(|port| self.in_scope(ctx, node, port))
            .collect::<Vec<_>>();

        let aside = self.l10n.msg(
            "inspector-node-aside",
            &args([("id", id.to_string()), ("ports", owned.len().to_string())]),
        );

        let body = open.then(|| {
            let port_rows = if owned.is_empty() {
                html! { <span class="data-empty">{self.l10n.text("inspector-no-ports")}</span> }
            } else {
                owned
                    .into_iter()
                    .map(|port| self.port(ctx, port))
                    .collect::<Html>()
            };

            html! {
                <div class="data-nested">
                    <div class={self.table_class(ctx)}>
                        <span class="data-heading">{self.l10n.text("inspector-properties")}</span>
                        {self.properties(ctx, &node.props)}
                    </div>

                    <div class="data-table">
                        <span class="data-heading">{self.l10n.text("inspector-ports")}</span>
                        {port_rows}
                    </div>
                </div>
            }
        });

        html! {
            <>
                {self.opener(ctx, id, open, node.label(), aside)}
                {body}
            </>
        }
    }

    /// One port of a node: a row that opens onto its own properties.
    fn port(&self, ctx: &Context<Self>, port: &GraphPort) -> Html {
        let id = port.id;
        let open = self.is_open(ctx, id);

        let aside = self.l10n.msg(
            "inspector-port-aside",
            &args([
                ("id", id.to_string()),
                ("direction", port.direction.long().to_owned()),
            ]),
        );

        let body = open.then(|| {
            html! {
                <div class="data-nested">
                    <div class={self.table_class(ctx)}>{self.properties(ctx, &port.props)}</div>
                </div>
            }
        });

        html! {
            <>
                {self.opener(ctx, id, open, port.label(), aside)}
                {body}
            </>
        }
    }

    /// The row that opens one object, said the same way at every depth.
    fn opener(
        &self,
        ctx: &Context<Self>,
        id: GlobalId,
        open: bool,
        name: String,
        aside: String,
    ) -> Html {
        let onclick = ctx.link().callback(move |_: MouseEvent| Msg::Toggle(id));

        // Embedded, this list is narrowed to what a rule matched, so the one
        // thing it cannot show is the port next to a match that *did not*
        // match, which is exactly what somebody looks for when a rule reaches
        // less than they meant. That is what the window is for, and this is the
        // way out to it.
        let whole = ctx.props().only.is_some().then(|| {
            let onclick = ctx.link().callback(move |e: MouseEvent| {
                // The row underneath opens on the same press otherwise.
                e.stop_propagation();
                Msg::Whole(id)
            });

            html! {
                <span
                    class="data-elsewhere"
                    title={self.l10n.text("inspector-whole-hint")}
                    data-test="inspector-whole"
                    {onclick}
                >
                    <span class={classes!("icon", WindowKind::Inspector.icon())} />
                </span>
            }
        });

        // Only the row that was asked for carries the ref, so there is one
        // element to scroll to rather than whichever was drawn last.
        let revealed = self.revealing(ctx) == Some(id);

        let node_ref = if revealed {
            self.revealed.clone()
        } else {
            NodeRef::default()
        };

        let icon = if open {
            "icon chevron-down"
        } else {
            "icon chevron-right"
        };

        html! {
            <button
                ref={node_ref}
                class={classes!("data-open", revealed.then_some("revealed"))}
                aria-expanded={open.to_string()}
                title={self.l10n.text("inspector-open-hint")}
                data-test="inspector-open"
                {onclick}
            >
                <span class={icon} />
                <span class="data-open-name">{name}</span>
                <span class="data-open-aside">{aside}</span>
                {whole}
            </button>
        }
    }
}

#[cfg(test)]
mod tests {
    use super::identifies;

    /// **What is hidden identifies, and what identifies is all that is hidden.**
    #[test]
    fn only_the_keys_that_merely_identify_are_hidden() {
        for key in [
            "object.serial",
            "object.path",
            "factory.id",
            "client.id",
            "node.id",
            "port.id",
        ] {
            assert!(identifies(key), "{key} should be hidden");
        }

        // Everything a rule names, and everything that says what a thing *is*.
        // `application.name` is here because it is the one `application.*` key
        // the registry announces, and it is what tells two streams apart.
        for key in [
            "node.name",
            "node.description",
            "node.nick",
            "media.class",
            "media.role",
            "application.name",
            "client.api",
            "port.name",
            "port.alias",
            "port.direction",
            "port.group",
            "audio.channel",
            "format.dsp",
        ] {
            assert!(!identifies(key), "{key} should be shown");
        }
    }
}
