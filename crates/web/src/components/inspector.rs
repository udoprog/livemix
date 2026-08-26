//! What the graph says about itself: every node livemix can see, the ports that
//! belong to it, and the whole property set each of them published.
//!
//! This is the reference a rule is written against. A rule names properties, and
//! nothing else in livemix ever shows one (the patchbay draws names and the
//! rules window draws matches, both of which are *conclusions*), so writing
//! anything past `node.name` meant guessing at what a device publishes, or
//! leaving the mixer for `pw-dump`.
//!
//! Three depths of the same shape: a node has properties and ports, and a port
//! has properties. So it is one nested `data-table` rather than three panels,
//! and everything below the top level is closed until it is asked for: a graph
//! of any size is thousands of properties, and all of them at once is not a list
//! anybody reads.
//!
//! It is embedded as readily as it is a window. Under a rule in the rules window
//! it is the same component, narrowed to what that rule matched, opened out
//! because a handful of objects is not a list to go digging in, and handed a
//! callback so that each property carries a button that adds it to the rule. One
//! component rather than two: an inline reading of a property that did not look
//! exactly like the window's would be a second answer to what a port publishes.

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
    /// Something this component reads moved.
    Changed,
    /// Open or close one node or one port.
    Toggle(GlobalId),
    /// A property was pressed, and goes to whoever asked for the button.
    Add(String, String),
    /// Show the properties that only identify an object, or hide them again.
    SetBookkeeping(bool),
    /// A keystroke in the field that narrows the list to what a rule catches.
    Filter(String),
    /// Which face of the menu that gives that rule to a channel is up, if any.
    Pick(Option<Picking>),
    /// Write the rule in the field onto one channel of one strip.
    Attach(PortId, u32),
    /// Show one object in the inspector *window*, with everything around it
    /// that a narrowed list is leaving out.
    Whole(GlobalId),
    SetOpenWindows(OpenWindows),
}

/// Which face of the menu that gives a rule to a channel is up.
///
/// **Two faces and not one flat list**, which is the same answer the matrix
/// gives about the same desk: a run of channels is read as the things it is
/// made of, and a list naming every side of every strip is twice as long and
/// says *Ch 1* four times. The windows menu's `Pane` is the shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Picking {
    /// Which strip, which is where it opens.
    Strip,
    /// Which side of the one that was pressed. Only ever reached for a stereo
    /// port: a mono one is a single channel, and a face offering the one answer
    /// already given is a press that can only say what is true.
    Side(PortId),
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    /// What a press elsewhere asked this list to show, and the press that asked.
    ///
    /// The press is part of it because asking twice is a real gesture: a match
    /// in the rules window is pressed to *go there*, and the second press has
    /// to go there again even though the answer has not changed. Every press
    /// carries a new revision, so two of them are two different values.
    ///
    /// One value and not two, because the two answers are exclusive: see
    /// [`Inspecting`].
    #[prop_or_default]
    pub(crate) aim: Option<(Inspecting, u64)>,
    /// What is open otherwise, as a set of *toggles* out of [`Self::opened`].
    ///
    /// A starting point rather than a controlled value (what is open is this
    /// list's own business while it is up), but every change is reported back
    /// through `ontoggle`, so what the window it is in remembers is what the
    /// list decided. The window is where it is remembered because there is a
    /// list per window, and the layout holding it is the *session's*: a row
    /// opened on one screen is opened on the screen beside it.
    ///
    /// These name PipeWire globals, which belong to one run of the daemon, so
    /// what a restart puts back may be a triangle opened against whatever
    /// object inherited the number. An id naming nothing at all opens nothing,
    /// which is how this comes up anyway.
    #[prop_or_default]
    pub(crate) toggled: Rc<BTreeSet<GlobalId>>,
    /// Reports what is open now, so the window can remember it.
    #[prop_or_default]
    pub(crate) ontoggle: Callback<Rc<BTreeSet<GlobalId>>>,
    /// Which ports to list, and by implication which nodes: the ones owning at
    /// least one of them. `None` is the whole graph, which is what the window
    /// shows.
    #[prop_or_default]
    pub(crate) only: Option<Rc<BTreeSet<GlobalId>>>,
    /// Whether everything starts on show.
    ///
    /// For a list already narrowed to what one rule matched, where a disclosure
    /// triangle would be one press between a question and its answer. The
    /// window's own list is thousands of properties and starts closed.
    #[prop_or_default]
    pub(crate) opened: bool,
    /// Given a property, what to do about it, which is how the rules window
    /// puts a button beside every one of them.
    ///
    /// The button is offered only where this is, so the window has none: there
    /// is nothing there for a condition to be added *to*.
    #[prop_or_default]
    pub(crate) on_add: Option<Callback<(String, String)>>,
}

pub(crate) struct Inspector {
    global: Global,
    _global_handle: ContextHandle<Global>,
    /// What this component watches. Held because dropping a listener is how you
    /// stop watching.
    _graph: Listener<()>,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
    open_windows: OpenWindows,
    _open_windows_handle: ContextHandle<OpenWindows>,
    /// Which nodes and ports have been *toggled* out of whatever
    /// [`Props::opened`] says. One set for both: a PipeWire global id is unique
    /// across every kind of object there is, so a port cannot collide with the
    /// node that owns it.
    ///
    /// Toggles rather than a set of what is open, so that a list which starts
    /// opened stays that way as objects come and go: a port appearing in a
    /// rule's matches is already on show, without this having to notice it
    /// arrived.
    toggled: BTreeSet<GlobalId>,
    /// The row a press elsewhere asked to be taken to, held so that it can be
    /// scrolled to once it has been drawn.
    revealed: NodeRef,
    /// Whether that scroll is still owed. Cleared as soon as it is done, or the
    /// list would jump back every time anything in the graph moved.
    scroll: bool,
    /// Whether the properties that only identify an object to PipeWire are on
    /// show; see [`BOOKKEEPING`].
    ///
    /// **Not persisted**, like the mixer's edit lock and for the same reason: it
    /// is a mode you turn on to answer one question, and a mode that outlives
    /// the session it was needed in is one nobody remembers turning on.
    bookkeeping: bool,
    /// What has been typed into the field that narrows the list, and the last
    /// rule that text parsed to.
    ///
    /// **Both, because a rule is typed a character at a time.** `node.name =
    /// "Fir` is not a rule and never will be, but it is the ordinary state of a
    /// field somebody is in the middle of using — so the text is what the field
    /// shows and the *last rule that parsed* is what the list is narrowed by.
    /// Read as "no rule", every keystroke inside a quoted string would flash the
    /// whole graph back on screen; read as "matches nothing", the list would
    /// empty itself under the hand instead. It holds still, and the field says
    /// `invalid` while it does.
    ///
    /// Stored nowhere, like [`Self::bookkeeping`] and the log window's search:
    /// it is a question somebody asked once.
    filter: String,
    rule: Option<Rule>,
    /// Which face of the menu that gives that rule to a channel is up.
    picking: Option<Picking>,
    /// The button that menu is anchored to.
    wire: NodeRef,
    /// The channel the rule was last written onto, so the row it was pressed on
    /// can say so.
    ///
    /// **A press whose whole result is elsewhere has to answer where it was
    /// pressed.** What this writes is a rule on a channel, which shows up in the
    /// rules window and on the patchbay and nowhere in here — so the row wears a
    /// tick, exactly as the windows menu's does for a mixer handed to another
    /// session. Forgotten when the menu goes away or the rule moves, since after
    /// either of those it would be a tick about something else.
    wired: Option<(PortId, u32)>,
}

/// The properties that say *which* object this is to PipeWire, rather than
/// anything about what it is.
///
/// **Every one of them appears on both a node and its ports**, which is what
/// makes them noise here rather than merely uninteresting: a node's list and
/// each of its ports' lists all open with the same four keys, and the two or
/// three lines that actually distinguish a port from its neighbour are pushed
/// down under them. `object.serial` and `object.path` are per object and so are
/// not even the *same* values — they are the same question asked at every level,
/// which is worse, because two numbers that differ read as though they mean
/// something.
///
/// Hidden rather than dropped: a rule is written against properties, and this
/// window is where you come to find out what an object publishes. The switch at
/// the head of the window puts them back.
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
    ///
    /// **It takes a rule, not a search.** This window is the reference a rule is
    /// written against, so the way to ask "which of these would that rule
    /// catch" is to write the rule — matched by the very
    /// [`Rule::is_match`] the server matches with, against the very properties
    /// listed underneath. A substring search over the drawn text would answer a
    /// different question and answer it differently: `node.name = "Firefox"`
    /// finds one device, the word *Firefox* finds every port of it and every
    /// stream that mentions it.
    ///
    /// Parsed on every keystroke and never committed, because nothing here is
    /// stored: what a rules field commits *to* is a link, and this one has no
    /// link until the press beside it is given a channel.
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
    ///
    /// **Two faces in one popover**, swapped in place: one backdrop, one Escape
    /// and one arrow walk, which is what `ui::ContextMenu` already keeps and
    /// what the windows menu's `Pane` is built out of. A strip first, then which
    /// side of it — and only where there is a side to ask about, since a mono
    /// port is one channel and a face offering it alone is a press that can only
    /// say what is already true.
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
                                    class="menu-option"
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
                            <span class="form-hint">{self.l10n.text(heading)}</span>
                            <div class="menu-list">{rows}</div>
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
                                class="menu-option"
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
                        <div class="menu-list">
                            <button
                                type="button"
                                class="menu-option"
                                title={self.l10n.text("inspector-wire-back")}
                                data-test="inspector-wire-back"
                                onclick={link.callback(|_: MouseEvent| {
                                    Msg::Pick(Some(Picking::Strip))
                                })}
                            >
                                <span class="icon arrow-left" />
                                <span class="fill">{self.l10n.text("windows-back")}</span>
                            </button>
                        </div>

                        <div class="menu-list">{sides}</div>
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
    ///
    /// **Two narrowings and not one**, because they answer two different
    /// people. `only` is what the surface around this list handed it — the
    /// rules window's matches — and the rule is what whoever is reading it
    /// typed into the field. Either alone is the ordinary case; both at once
    /// is a rule being tried out against a list already narrowed to what
    /// another one caught, and dropping one for the other would be answering a
    /// question nobody asked.
    ///
    /// The rule is matched exactly as the server matches it, against the port's
    /// properties over its node's ([`api::GraphPort::matched`]) — the same call
    /// `Rules` makes to say what a stored rule reaches. What is being tried out
    /// here is therefore the thing that would be stored, not a search over the
    /// text of a list.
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
    ///
    /// What is held is a set of *toggles*, so this is the starting state with
    /// whatever has been pressed since flipped out of it.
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
    ///
    /// Every write of the set goes through here, for the reason every other
    /// thing a window shows is reported: the window is what remembers it, and a
    /// write that skipped this would leave the list showing one thing and the
    /// arrangement holding another.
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
    ///
    /// Every property, in key order, and never a chosen few: which of them turns
    /// out to matter is the question this exists to answer. Where a caller has
    /// given somewhere for a property to go, each row grows a button that sends
    /// it there.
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
    ///
    /// A port is drawn inside its node, so revealing one means opening the node
    /// as well; otherwise the row being scrolled to is not on the page at all.
    ///
    /// **Each answer puts the other down.** A press naming an object is asking
    /// for everything around it, which is exactly what a filter left standing
    /// would be hiding — and a press naming a rule is asking for everything else
    /// gone, which is not a list to scroll somewhere in.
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
    ///
    /// The list is short and the cost of getting it wrong is asymmetric: one key
    /// too many and a property somebody needs is invisible until they find a
    /// switch; one too few and the noise this exists to remove is still there.
    /// So both directions are stated, and the second is the one worth having —
    /// it is the keys a rule is actually written against.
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
