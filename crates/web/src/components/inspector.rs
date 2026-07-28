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
//! has properties. So it is one nested [`data-table`](crate::components) rather
//! than three panels, and everything below the top level is closed until it is
//! asked for — a graph of any size is thousands of properties, and all of them
//! at once is not a list anybody reads.

use std::collections::{BTreeMap, BTreeSet};

use api::{GlobalId, GraphNode, GraphPort};
use wasm_bindgen::UnwrapThrowExt;
use web_sys::Element;
use yew::prelude::*;

use crate::Global;
use crate::l10n::{L10n, args};
use crate::state::Listener;

pub(crate) enum Msg {
    SetL10n(L10n),
    /// Something this component reads moved.
    Changed,
    /// Open or close one node or one port.
    Toggle(GlobalId),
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
}

pub(crate) struct Inspector {
    global: Global,
    _global_handle: ContextHandle<Global>,
    /// What this component watches. Held because dropping a listener is how you
    /// stop watching.
    _graph: Listener<()>,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
    /// Which nodes and ports are open. One set for both: a PipeWire global id is
    /// unique across every kind of object there is, so a port cannot collide
    /// with the node that owns it.
    open: BTreeSet<GlobalId>,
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

        let mut this = Self {
            global,
            _global_handle,
            _graph,
            l10n,
            _l10n_handle,
            open: BTreeSet::new(),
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

    fn update(&mut self, _: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
            Msg::Changed => true,
            Msg::Toggle(id) => {
                if !self.open.remove(&id) {
                    self.open.insert(id);
                }

                true
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let nodes = self.global.graph_nodes().borrow();
        let ports = self.global.graph_ports().borrow();

        // By what the node is called rather than by id, which is the order the
        // daemon happened to build the graph in. Two nodes can be called the
        // same thing, so the id breaks the tie and also puts them side by side,
        // which is exactly where you want them when working out what tells them
        // apart.
        let mut listed = nodes.values().collect::<Vec<_>>();
        listed.sort_by_key(|node| (node.label(), node.id.get()));

        if listed.is_empty() {
            return html! {
                <p class="config-empty">{self.l10n.text("inspector-empty")}</p>
            };
        }

        let rows = listed
            .into_iter()
            .map(|node| self.node(ctx, node, &ports))
            .collect::<Html>();

        html! {
            <div class="rows inspector-page">
                <span class="form-hint">{self.l10n.text("inspector-hint")}</span>
                <div class="data-table">{rows}</div>
            </div>
        }
    }
}

impl Inspector {
    /// Open what a press elsewhere named, and everything above it.
    ///
    /// A port is drawn inside its node, so revealing one means opening the node
    /// as well — otherwise the row being scrolled to is not on the page at all.
    fn reveal(&mut self, ctx: &Context<Self>) {
        let Some((id, _)) = ctx.props().reveal else {
            return;
        };

        self.open.insert(id);

        if let Some(port) = self.global.graph_ports().borrow().get(&id) {
            self.open.insert(port.node);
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
        let open = self.open.contains(&id);

        // Its own ports, in the order the node published them, which is the
        // order a device numbers its channels in.
        let owned = ports
            .values()
            .filter(|port| port.node == id)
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
                    <div class="data-table">
                        <span class="data-heading">{self.l10n.text("inspector-properties")}</span>
                        {properties(&node.props)}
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
        let open = self.open.contains(&id);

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
                    <div class="data-table">{properties(&port.props)}</div>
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
            </button>
        }
    }
}

/// A property set as rows of the table it is placed in.
///
/// Every property, in key order, and never a chosen few: which of them turns out
/// to matter is the question this window exists to answer.
fn properties(props: &api::Props) -> Html {
    if props.is_empty() {
        return html! { <span class="data-empty">{"—"}</span> };
    }

    props
        .iter()
        .map(|(key, value)| {
            html! {
                <div class="data-row" key={key.clone()}>
                    <span class="data-key">{key.clone()}</span>
                    <span class="data-value">{value.clone()}</span>
                </div>
            }
        })
        .collect()
}
