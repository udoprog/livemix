//! What the graph says about itself: every node livemix can see, the ports that
//! belong to it, and the whole property set each of them published.
//!
//! This is the reference a rule is written against. A rule names properties, and
//! nothing else in livemix ever shows one — the patchbay draws names and the
//! rules window draws matches, both of which are *conclusions* — so writing
//! anything past `node.name` meant guessing at what a device publishes, or
//! leaving the mixer for `pw-dump`.
//!
//! Three depths of the same shape: a node has properties and ports, and a port
//! has properties. So it is one nested `data-table` rather than three panels,
//! and everything below the top level is closed until it is asked for — a graph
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

use api::{GlobalId, GraphNode, GraphPort};
use wasm_bindgen::UnwrapThrowExt;
use web_sys::Element;
use yew::prelude::*;

use crate::Global;
use crate::l10n::{L10n, args};
use crate::state::Listener;
use crate::ui::{OpenWindows, WindowId};

pub(crate) enum Msg {
    SetL10n(L10n),
    /// Something this component reads moved.
    Changed,
    /// Open or close one node or one port.
    Toggle(GlobalId),
    /// A property was pressed, and goes to whoever asked for the button.
    Add(String, String),
    /// Show one object in the inspector *window*, with everything around it
    /// that a narrowed list is leaving out.
    Whole(GlobalId),
    SetOpenWindows(OpenWindows),
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    /// An object to open and scroll to, and the press that asked for it.
    ///
    /// The press is part of it because asking twice is a real gesture: a match
    /// in the rules window is pressed to *go there*, and the second press has
    /// to go there again even though the answer has not changed. Every press
    /// carries a new revision, so two of them are two different values.
    ///
    /// What is open otherwise is this component's own state and is never
    /// stored: a graph id belongs to one run of the daemon, so a layout that
    /// put back a disclosure triangle would be putting it back against whatever
    /// object happened to inherit the number.
    #[prop_or_default]
    pub(crate) reveal: Option<(GlobalId, u64)>,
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
    /// Given a property, what to do about it — which is how the rules window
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
    /// opened stays that way as objects come and go — a port appearing in a
    /// rule's matches is already on show, without this having to notice it
    /// arrived.
    toggled: BTreeSet<GlobalId>,
    /// The row a press elsewhere asked to be taken to, held so that it can be
    /// scrolled to once it has been drawn.
    revealed: NodeRef,
    /// Whether that scroll is still owed. Cleared as soon as it is done, or the
    /// list would jump back every time anything in the graph moved.
    scroll: bool,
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
            toggled: BTreeSet::new(),
            revealed: NodeRef::default(),
            scroll: false,
        };

        // A window opened *by* a press that named something starts with it
        // open, rather than one press away from it.
        this.reveal(ctx);
        this
    }

    fn changed(&mut self, ctx: &Context<Self>, old: &Self::Properties) -> bool {
        if ctx.props().reveal != old.reveal {
            self.reveal(ctx);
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

                true
            }
            Msg::Add(key, value) => {
                if let Some(on_add) = &ctx.props().on_add {
                    on_add.emit((key, value));
                }

                false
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
        let scoped = |node: &GraphNode| match &ctx.props().only {
            Some(only) => ports
                .values()
                .any(|port| port.node == node.id && only.contains(&port.id)),
            None => true,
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

            return html! {
                <p class="config-empty">{self.l10n.text("inspector-empty")}</p>
            };
        }

        let rows = listed
            .into_iter()
            .map(|node| self.node(ctx, node, &ports))
            .collect::<Html>();

        // Embedded, it is part of what is around it: no page padding and no
        // explanation, because the rule above it is the explanation.
        if ctx.props().only.is_some() {
            return html! { <div class="data-table">{rows}</div> };
        }

        html! {
            <div class="rows inspector-page">
                <span class="form-hint">{self.l10n.text("inspector-hint")}</span>
                <div class="data-table">{rows}</div>
            </div>
        }
    }
}

impl Inspector {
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
        if props.is_empty() {
            return html! { <span class="data-empty">{"—"}</span> };
        }

        props
            .iter()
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

    /// Open what a press elsewhere named, and everything above it.
    ///
    /// A port is drawn inside its node, so revealing one means opening the node
    /// as well — otherwise the row being scrolled to is not on the page at all.
    fn reveal(&mut self, ctx: &Context<Self>) {
        let Some((id, _)) = ctx.props().reveal else {
            return;
        };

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
        // order a device numbers its channels in — and only those in scope.
        let owned = ports
            .values()
            .filter(|port| port.node == id)
            .filter(|port| match &ctx.props().only {
                Some(only) => only.contains(&port.id),
                None => true,
            })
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

        // Embedded, this list is narrowed to what a rule matched — so the one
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
                    <span class={classes!("icon", WindowId::Inspector.icon())} />
                </span>
            }
        });

        // Only the row that was asked for carries the ref, so there is one
        // element to scroll to rather than whichever was drawn last.
        let node_ref = match ctx.props().reveal {
            Some((revealed, _)) if revealed == id => self.revealed.clone(),
            _ => NodeRef::default(),
        };

        let icon = if open {
            "icon chevron-down"
        } else {
            "icon chevron-right"
        };

        html! {
            <button
                ref={node_ref}
                class={classes!("data-open", (ctx.props().reveal.map(|(id, _)| id) == Some(id)).then_some("revealed"))}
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
