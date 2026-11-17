//! What the graph says about itself: every node livemix can see, the ports that
//! belong to it, and the whole property set each of them published.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use api::{Color, Direction, GlobalId, GraphNode, GraphPort, PortId, Rule};

use sockel::{Gap, stack};
use web_sys::{Element, HtmlInputElement};
use yew::prelude::*;

use crate::Global;
use crate::class;
use crate::components::{
    BarHost, Note, RelatedItem, RelatedToolbar, Swatch, Switch, channel_side, form,
};
use crate::ctx::link_ctx;
use crate::l10n::{Phrases, args};
use crate::state::Listener;
use crate::ui::{ContextMenu, Inspecting, MenuItem, MenuRow, OpenWindows, WindowKind, press};

pub(crate) enum Msg {
    SetL10n(Phrases),
    Changed,
    Toggle(GlobalId),
    Add(String, String),
    SetBookkeeping(bool),
    ViewMenu(bool),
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
    #[prop_or_default]
    pub(crate) menus: BarHost,
}

pub(crate) struct Inspector {
    global: Global,
    _global_handle: Option<ContextHandle<Global>>,
    _graph: Listener<()>,
    l10n: Phrases,
    _l10n_handle: Option<ContextHandle<Phrases>>,
    open_windows: OpenWindows,
    _open_windows_handle: Option<ContextHandle<OpenWindows>>,
    toggled: BTreeSet<GlobalId>,
    revealed: NodeRef,
    scroll: bool,
    bookkeeping: bool,
    view_menu: bool,
    view_anchor: NodeRef,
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
        let (global, _global_handle) = link_ctx::<Self, Global>(ctx.link(), Callback::noop());

        let _graph = global.on_graph(ctx.link().callback(|()| Msg::Changed));

        let (l10n, _l10n_handle) = link_ctx(ctx.link(), ctx.link().callback(Msg::SetL10n));

        let (open_windows, _open_windows_handle) =
            link_ctx(ctx.link(), ctx.link().callback(Msg::SetOpenWindows));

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
            view_menu: false,
            view_anchor: NodeRef::default(),
            filter: String::new(),
            rule: None,
            picking: None,
            wire: NodeRef::default(),
            wired: None,
        };

        this.aim(ctx);
        this
    }

    fn changed(&mut self, ctx: &Context<Self>, old: &Self::Properties) -> bool {
        if ctx.props().aim != old.aim {
            self.aim(ctx);
        }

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
            Msg::ViewMenu(open) => {
                if self.view_menu == open {
                    return false;
                }

                self.view_menu = open;
                true
            }
            Msg::Filter(text) => {
                if text.is_empty() {
                    self.rule = None;
                } else if let Ok(rule) = Rule::parse(&text) {
                    self.rule = Some(rule);
                }

                self.filter = text;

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

        let scoped = |node: &GraphNode| {
            if ctx.props().only.is_none() && self.rule.is_none() {
                return true;
            }

            ports
                .values()
                .any(|port| port.node == node.id && self.in_scope(ctx, node, port))
        };

        let mut listed = nodes
            .values()
            .filter(|node| scoped(node))
            .collect::<Vec<_>>();
        listed.sort_by_key(|node| (node.label(), node.id.get()));

        if listed.is_empty() {
            if ctx.props().only.is_some() {
                return Html::default();
            }
        }

        let rows = if listed.is_empty() {
            let empty = if self.rule.is_some() {
                "inspector-filter-none"
            } else {
                "inspector-empty"
            };

            html! { <p class={class::EMPTY_PAGE}>{self.l10n.text(empty)}</p> }
        } else {
            listed
                .into_iter()
                .map(|node| self.node(ctx, node, &ports))
                .collect::<Html>()
        };

        if ctx.props().only.is_some() {
            return html! { <div class={class::DATA_TABLE}>{rows}</div> };
        }

        let ontoggle = ctx.link().callback(Msg::SetBookkeeping);

        html! { <div class={stack(Gap::Tight)}>{for [
            self.command_bar(ctx),
            html! {
                <Note
                    class={class::INSET}
                    text={self.l10n.text("inspector-hint")}
                    detail={self.l10n.text("inspector-hint-detail")}
                />
            },
            html! {
                <div class={form::class(false)}>
                    {self.filter_row(ctx)}
                    {form::setting(
                        &self.l10n,
                        "inspector-bookkeeping",
                        "inspector-bookkeeping-hint",
                        html! {
                            <Switch
                                on={self.bookkeeping}
                                onchange={ontoggle}
                                test="inspector-bookkeeping"
                            />
                        },
                        None,
                    )}
                </div>
            },
            html! { <div class={class::DATA_TABLE}>{rows}</div> },
        ]}</div> }
    }
}

impl Inspector {
    /// **The window's own band of menus.** One menu, View, holding the single
    /// thing that changes what the window shows rather than what it is looking
    /// at. The switch below keeps its row as well: identifiers are dropped out
    /// of a property table silently, and a reader who never opened the menu
    /// has to be able to see from the page itself why a device published less
    /// than it did a moment ago.
    fn command_bar(&self, ctx: &Context<Self>) -> Html {
        let items = vec![RelatedItem {
            test: "inspector-view",
            icon: "eye",
            tooltip: self.l10n.text("inspector-view-hint").into(),
            label: Some(self.l10n.text("inspector-view").into()),
            opens: true,
            node_ref: self.view_anchor.clone(),
            onpress: ctx.link().callback(|_: MouseEvent| Msg::ViewMenu(true)),
            ..Default::default()
        }];

        html! {
            <>
                <RelatedToolbar
                    label={self.l10n.text("inspector-menus-label")}
                    host={ctx.props().menus.clone()}
                    {items}
                />
                {self.view_menu(ctx)}
            </>
        }
    }

    /// **What the list is showing.** The one row here stands a switch in the
    /// page as well; this is where it is found by name by somebody who went
    /// looking for it in the menus rather than scrolling to it.
    fn view_menu(&self, ctx: &Context<Self>) -> Html {
        if !self.view_menu {
            return Html::default();
        }

        let link = ctx.link();
        let bookkeeping = self.bookkeeping;

        html! {
            <ContextMenu
                icon="eye"
                prompt={self.l10n.text("inspector-view")}
                anchor={self.view_anchor.clone()}
                on_close={link.callback(|()| Msg::ViewMenu(false))}
            >
                {MenuRow::new(
                    "inspector-view-bookkeeping",
                    "hashtag",
                    self.l10n.text("inspector-bookkeeping-hint"),
                    self.l10n.text("inspector-bookkeeping"),
                    link.batch_callback(move |_: MouseEvent| {
                        vec![Msg::ViewMenu(false), Msg::SetBookkeeping(!bookkeeping)]
                    }),
                )
                .toggle(bookkeeping)
                .render()}
            </ContextMenu>
        }
    }

    /// The field that narrows the list, and what stands beside it.
    fn filter_row(&self, ctx: &Context<Self>) -> Html {
        let oninput = ctx.link().callback(|e: InputEvent| {
            let input: HtmlInputElement = e.target_unchecked_into();
            Msg::Filter(input.value())
        });

        let invalid = !self.filter.is_empty() && Rule::parse(&self.filter).is_err();

        let armed = self.rule.is_some();

        let onwire = ctx
            .link()
            .callback(|_: MouseEvent| Msg::Pick(Some(Picking::Strip)));

        let filter_field = form::setting(
            &self.l10n,
            "inspector-filter",
            "inspector-filter-hint",
            html! {
                <div class={class::JOINED}>
                    <input
                        class={classes!(class::INPUT_TEXT, class::INPUT_RULE, class::SOFT_FIELD, invalid.then_some(class::INVALID))}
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
                        class={classes!(sockel::class::BUTTON, sockel::class::ICON)}
                        disabled={!armed}
                        title={self.l10n.text("inspector-wire")}
                        data-test="inspector-wire"
                        onclick={onwire}
                    >
                        <icon name="link" />
                    </button>
                </div>
            },
            None,
        );

        html! {
            <>
                {filter_field}
                {self.wire_menu(ctx)}
            </>
        }
    }

    /// The menu that gives the rule in the field to a channel.
    fn wire_menu(&self, ctx: &Context<Self>) -> Html {
        let Some(picking) = self.picking else {
            return Html::default();
        };

        if self.rule.is_none() {
            return Html::default();
        }

        let link = ctx.link();
        let ports = self.global.ports().borrow();

        let body = match picking {
            Picking::Strip => {
                let side = |direction: Direction, heading: &'static str| -> Html {
                    let rows = ports
                        .values()
                        .filter(|port| port.direction == direction)
                        .map(|port| {
                            let (id, channels) = (port.id, port.endpoint_count());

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

                            let mark = if self.wired == Some((id, 0)) {
                                html! { <icon name="check" class={class::MENU_GLYPH} /> }
                            } else if channels > 1 {
                                html! { <icon name="chevron-right" class={class::MENU_GLYPH} /> }
                            } else {
                                Html::default()
                            };

                            html! {
                                <MenuItem
                                    key={id.to_string()}
                                    test="inspector-wire-strip"
                                    {onclick}
                                >
                                    {swatch}
                                    <span class={class::FILL}>{port.name.clone()}</span>
                                    {mark}
                                </MenuItem>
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

                let sides = (0..port.endpoint_count())
                    .map(|channel| {
                        let channel = channel as u32;

                        let onclick = link.callback(move |_: MouseEvent| Msg::Attach(id, channel));

                        let mark = (self.wired == Some((id, channel)))
                            .then(|| html! { <icon name="check" class={class::MENU_GLYPH} /> });

                        html! {
                            <MenuItem
                                key={channel}
                                test="inspector-wire-side"
                                {onclick}
                            >
                                <span class={class::FILL}>
                                    {if port.midi_enabled && channel as usize == port.kind.channels() {
                                        self.l10n.text("kind-midi").to_string()
                                    } else {
                                        channel_side(channel as usize, port.kind.channels()).to_string()
                                    }}
                                </span>
                                {mark}
                            </MenuItem>
                        }
                    })
                    .collect::<Html>();

                html! {
                    <>
                        <menu-group>
                            <MenuItem
                                title={self.l10n.text("inspector-wire-back")}
                                test="inspector-wire-back"
                                onclick={link.callback(|_: MouseEvent| {
                                    Msg::Pick(Some(Picking::Strip))
                                })}
                            >
                                <icon name="arrow-left" class={class::MENU_GLYPH} />
                                <span class={class::FILL}>{self.l10n.text("windows-back")}</span>
                            </MenuItem>
                        </menu-group>

                        <separator />

                        <menu-group>{sides}</menu-group>
                    </>
                }
            }
        };

        let prompt = match picking {
            Picking::Strip => self.l10n.text("inspector-wire-prompt").into(),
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
            class::DATA_TABLE,
            ctx.props().on_add.is_some().then_some(class::ACTIONABLE)
        )
    }

    /// A property set as rows of the table it is placed in.
    fn properties(&self, ctx: &Context<Self>, props: &api::Props) -> Html {
        let hiding = ctx.props().only.is_none() && !self.bookkeeping;

        let shown = props
            .iter()
            .filter(|(key, _)| !hiding || !identifies(key))
            .collect::<Vec<_>>();

        if shown.is_empty() {
            return html! { <span class={class::EMPTY_NOTE}>{"-"}</span> };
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
                            class={class::DATA_ACTION}
                            title={self.l10n.text("inspector-add-condition")}
                            data-test="add-condition"
                            {onclick}
                        >
                            <icon name="plus" />
                        </button>
                    }
                });

                html! {
                    <div class={class::DATA_ROW} key={key.clone()}>
                        <span class={class::DATA_KEY}>{key.clone()}</span>
                        <span class={class::DATA_VALUE}>{value.clone()}</span>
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
                html! { <span class={class::EMPTY_NOTE}>{self.l10n.text("inspector-no-ports")}</span> }
            } else {
                owned
                    .into_iter()
                    .map(|port| self.port(ctx, port))
                    .collect::<Html>()
            };

            html! {
                <div class={classes!(stack(Gap::Tight), class::DATA_NESTED)}>
                    <div class={self.table_class(ctx)}>
                        <span class={class::DATA_HEADING}>{self.l10n.text("inspector-properties")}</span>
                        {self.properties(ctx, &node.props)}
                    </div>

                    <div class={class::DATA_TABLE}>
                        <span class={class::DATA_HEADING}>{self.l10n.text("inspector-ports")}</span>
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
                (
                    "direction",
                    self.l10n.text(port.direction.long()).to_string(),
                ),
            ]),
        );

        let body = open.then(|| {
            html! {
                <div class={classes!(stack(Gap::Tight), class::DATA_NESTED)}>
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

        let whole = ctx.props().only.is_some().then(|| {
            let onclick = ctx.link().callback(move |e: MouseEvent| {
                e.stop_propagation();
                Msg::Whole(id)
            });

            html! {
                <span
                    class={class::DATA_ELSEWHERE}
                    title={self.l10n.text("inspector-whole-hint")}
                    data-test="inspector-whole"
                    role="button"
                    tabindex="0"
                    {onclick}
                    onkeydown={press()}
                >
                    <icon name={WindowKind::Inspector.icon()} />
                </span>
            }
        });

        let revealed = self.revealing(ctx) == Some(id);

        let node_ref = if revealed {
            self.revealed.clone()
        } else {
            NodeRef::default()
        };

        let icon = if open {
            "chevron-down"
        } else {
            "chevron-right"
        };

        html! {
            <button
                ref={node_ref}
                class={classes!(class::DATA_OPEN, revealed.then_some(class::REVEALED))}
                aria-expanded={open.to_string()}
                title={self.l10n.text("inspector-open-hint")}
                data-test="inspector-open"
                {onclick}
            >
                <icon name={icon} />
                <span class={classes!(class::DATA_OPEN_NAME, revealed.then_some(class::REVEALED))}>{name}</span>
                <span class={class::DATA_OPEN_ASIDE}>{aside}</span>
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
