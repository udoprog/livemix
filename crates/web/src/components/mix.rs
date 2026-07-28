use std::collections::BTreeMap;

use api::{Direction, Kind};
use musli_web::web03::prelude::*;
use wasm_bindgen::UnwrapThrowExt;
use web_sys::HtmlInputElement;
use yew::prelude::*;
use yew::virtual_dom::VList;

use crate::Global;
use crate::components::mix_view::{PAGE_ALL, PAGE_SIZES};
use crate::components::{
    Feeding, Group, Landing, MixConfig, MixView, MixViewId, Strip, StripKey, StripTarget,
};
use crate::l10n::{L10n, args};
use crate::state::{Change, Listener};

/// What an empty slot at the end of a run of strips adds when pressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Add {
    Port(Direction),
    Bus,
    Dca,
}

pub(crate) enum Msg {
    /// Something the mixer draws moved. Which one is not worth distinguishing
    /// here: what this surface decides is which strips there are and where they
    /// stand, and every one of them is rebuilt from the model on each render.
    ///
    /// What is *on* a strip does not reach here at all. A strip watches its own
    /// fader; see [`Strip`].
    Redraw,
    SetMixView(MixView),
    SetL10n(L10n),
    /// Turn one group to another page of its strips.
    SetPage(Group, usize),
    /// Change this view's own arrangement: which groups it shows, how many at a
    /// time, and what it is called.
    SetConfig(MixConfig),
    /// Add a port to one side of the surface, with a default configuration.
    AddPort(Direction),
    /// Add a bus, with a default configuration.
    AddBus,
    /// Add a DCA. It carries no signal, so there is no layout to choose.
    AddDca,
    /// A strip was carried over one of a group's pages, off it again, or
    /// released on it — which sends it to the end of that page.
    DragOverPage(Group, usize),
    DragLeavePage(Group, usize),
    DropOnPage(Group, usize),
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    /// Which mixer this is. Part of the window's identity, so two mixers are two
    /// windows with two arrangements.
    pub(crate) view: MixViewId,
    pub(crate) ready: bool,
    pub(crate) onwebsocketerror: Callback<ws::Error>,
}

pub(crate) struct Mix {
    global: Global,
    _global_handle: ContextHandle<Global>,
    /// What this component is watching. Held because dropping a listener is how
    /// you stop watching.
    _ports: Listener<Change<api::PortId>>,
    _order: Listener<()>,
    _buses: Listener<Change<api::BusId>>,
    _dcas: Listener<Change<api::DcaId>>,
    /// What every mixer shows, which of them are unlocked, which sends are on
    /// show and what a drag is carrying. Owned above the mixer because the first
    /// of those is persisted — the surface comes back the way it was left — and
    /// because the strips read the rest of it for themselves. All of it is asked
    /// by `ctx.props().view`: this component is one mixer, and no answer is the
    /// same for the tab beside it.
    view: MixView,
    _view_handle: ContextHandle<MixView>,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
    /// Which page each group is turned to. Not remembered anywhere: a page is
    /// where you happen to be looking, not a setting.
    pages: BTreeMap<Group, usize>,
}

impl Component for Mix {
    type Message = Msg;
    type Properties = Props;

    #[inline]
    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = ctx
            .link()
            .context::<Global>(Callback::noop())
            .expect_throw("missing global");

        // The mixer decides which strips there are and what order they stand in,
        // so it watches exactly that: a port or a bus arriving or leaving, and
        // them being reordered. Nothing else in the model redraws it — not even
        // a chain, which is the strip's own to watch.
        let link = ctx.link();

        let _ports = global.on_ports(link.callback(|_| Msg::Redraw));
        let _order = global.on_order(link.callback(|()| Msg::Redraw));
        let _buses = global.on_buses(link.callback(|_| Msg::Redraw));
        let _dcas = global.on_dcas(link.callback(|_| Msg::Redraw));

        let (view, _view_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetMixView))
            .expect_throw("missing mix view");

        let (l10n, _l10n_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetL10n))
            .expect_throw("missing l10n");

        Self {
            global,
            _global_handle,
            _ports,
            _order,
            _buses,
            _dcas,
            view,
            _view_handle,
            l10n,
            _l10n_handle,
            pages: BTreeMap::new(),
        }
    }

    #[inline]
    fn changed(&mut self, ctx: &Context<Self>, old: &Self::Properties) -> bool {
        // Destructured rather than listed, for the reason in "Changing
        // something from the browser": a prop added later and left off a list
        // is a surface that goes on drawing what it had. Nothing here is a
        // callback, so all of it counts.
        let Props {
            view,
            ready,
            onwebsocketerror: _,
        } = ctx.props();

        *view != old.view || *ready != old.ready
    }

    #[inline]
    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::Redraw => true,
            Msg::SetMixView(view) => {
                // Every group starts again from the top when the page size
                // changes: the strip that was in front of you is on a different
                // page now, and there is no sensible page to be on if it is not
                // the first. Hiding a group is not that — the strips have not
                // moved, only the groups around them — so it leaves the pages
                // alone.
                if view.config(ctx.props().view).page_size
                    != self.view.config(ctx.props().view).page_size
                {
                    self.pages.clear();
                }

                self.view = view;
                true
            }
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
            Msg::SetConfig(config) => {
                self.view.set_config(ctx.props().view, config);
                false
            }
            Msg::SetPage(group, page) => {
                if self.pages.insert(group, page) == Some(page) {
                    return false;
                }

                true
            }
            // The server names what it creates: it is what knows which names are
            // already taken. Everything else about a new port or bus is set
            // afterwards, from its own strip.
            Msg::AddPort(direction) => {
                self.global.add_port(direction, Kind::Mono);
                false
            }
            Msg::AddBus => {
                // A bus is a mix, and a mix is stereo unless there is a reason
                // for it not to be.
                self.global.add_bus(Kind::Stereo);
                false
            }
            Msg::AddDca => {
                self.global.add_dca();
                false
            }
            Msg::DragOverPage(group, page) => {
                self.view.drag_over(Landing::Page(group, page));
                false
            }
            Msg::DragLeavePage(group, page) => {
                self.view.drag_leave(Landing::Page(group, page));
                false
            }
            Msg::DropOnPage(group, page) => {
                let Some(source) = self.view.drop_on(Landing::Page(group, page)) else {
                    return false;
                };

                let Some(delta) = self.distance_to_page(ctx, group, page, source) else {
                    return false;
                };

                // A strip already standing last on the page it was dropped on
                // has nowhere to go. Unlike a drop on a strip, which cannot be
                // a strip's own place, this is a drop the surface will happily
                // offer — so it is refused here rather than sent as a move of
                // no places.
                if delta == 0 {
                    return false;
                }

                source.reorder(&self.global, delta);
                false
            }
        }
    }

    fn rendered(&mut self, ctx: &Context<Self>, _: bool) {
        if ctx.props().ready {
            crate::e2e::page("page-mix");
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let buses = self.global.buses().borrow();
        let config = self.view.config(ctx.props().view);
        let editing = self.view.editing(ctx.props().view);

        // What this mixer's inputs section has been given over to. Read from the
        // shared view state rather than kept here: the button that sets it is on
        // a strip, and a strip is told which mixer it is drawn in and no more.
        let feeding = self.view.feeding(ctx.props().view);

        let direction_strips = |direction: Direction| {
            let shown = match direction {
                // Sends take the inputs' place, so asking for them is asking for
                // this section whatever the toggle says: a press that produced
                // nothing visible would read as a broken button, and the toggle
                // is about the input strips rather than about the slot they sit
                // in.
                Direction::Input => config.show_inputs || feeding.is_some(),
                Direction::Output => config.show_outputs,
            };

            if !shown {
                return None;
            }

            // Send to fader. The section keeps its place and its shape and says
            // which bus it is showing, so what changed is legible without
            // hunting for what moved. Not paged: the sends are the routes that
            // exist rather than a run that grows, and a page control here would
            // be paging something the inputs beside it are not. It stands in for
            // the inputs, so it wears the icon of whatever it has been given
            // over to rather than the one the inputs would have had.
            //
            // A strip that is no longer there answers `None` and the section
            // goes back to being the inputs, rather than the inputs section
            // disappearing along with the bus somebody removed: what it was
            // given over to is stored, so it outlives the thing it names.
            let given_over = feeding.filter(|_| direction == Direction::Input).and_then(
                |feeding| match feeding {
                    Feeding::Bus(bus_id) => {
                        let bus = buses.get(&bus_id)?;

                        Some((
                            self.l10n
                                .msg("mix-group-sends", &args([("bus", bus.name.as_str())])),
                            Group::Buses.icon(),
                            self.send_strips(ctx, bus),
                        ))
                    }
                    Feeding::Dca(dca_id) => {
                        let dcas = self.global.dcas().borrow();
                        let dca = dcas.get(&dca_id)?;

                        Some((
                            self.l10n
                                .msg("mix-group-rides", &args([("dca", dca.name.as_str())])),
                            Group::Dcas.icon(),
                            self.ride_strips(ctx, dca),
                        ))
                    }
                },
            );

            if let Some((title, icon, strips)) = given_over {
                return Some(html! {
                    <group>
                        <h4 class="group-title">
                            <span class={classes!("icon", icon)} aria-hidden="true" />
                            <span class="group-name" data-test="sends-title">{title}</span>
                        </h4>

                        <strips>
                            {for strips}
                        </strips>
                    </group>
                });
            }

            let ports = self.global.ports().borrow();
            let group = Group::Ports(direction);

            // A hidden strip is drawn while the surface is unlocked, marked, and
            // gone once it is locked again. Filtering before paging so that a
            // locked page holds the strips it shows rather than gaps where the
            // hidden ones were.
            let of_direction = ports
                .values()
                .filter(|p| p.direction == direction)
                .filter(|p| editing || config.shows(StripKey::Port(direction, p.id)))
                .collect::<Vec<_>>();

            let (page, on_page) = self.page_of(ctx, group, &of_direction);

            Some(html! {
                <group>
                    <h4 class="group-title">
                        <span class={classes!("icon", group.icon())} aria-hidden="true" />
                        <span class="group-name">{direction.long()}</span>
                    </h4>

                    <strips>
                        {self.page_column(ctx, group, page, of_direction.len())}

                        {for on_page.iter().map(|p| self.strip(ctx, StripTarget::Port(direction, p.id)))}

                        if editing {
                            {self.add_strip(ctx, Add::Port(direction))}
                        }
                    </strips>
                </group>
            })
        };

        // A bus is one strip here, and only one: the sends feeding it are shown
        // where the inputs are, not beside it. See `Feeding`.
        //
        // A bus whose sends are on show is itself always shown, whatever the
        // Buses toggle says, because the bus strip carries the button that turns
        // them off again — hiding it would leave the surface stuck showing sends
        // with nothing to press.
        let bus_strip = |bus: &&crate::state::Bus| -> Option<Html> {
            let bus_id = bus.id;
            let sending = feeding == Some(Feeding::Bus(bus_id));

            if !sending && !config.show_buses {
                return None;
            }

            // Hidden in this view, and the surface locked: nothing to draw. The
            // bus showing its sends is the exception, since it carries the
            // button that puts the inputs back.
            if !editing && !sending && !config.shows(StripKey::Bus(bus_id)) {
                return None;
            }

            Some(self.strip(ctx, StripTarget::Bus(bus_id)))
        };

        let mut inner = VList::default();
        inner.extend(direction_strips(Direction::Input));

        // A bus's own routes are shown beside it, so a page holds that many
        // buses rather than that many strips: paging by strip would cut a bus
        // off from the sends feeding it.
        let all_buses = buses.values().collect::<Vec<_>>();
        let (bus_page, shown_buses) = self.page_of(ctx, Group::Buses, &all_buses);
        let bus_group = shown_buses.iter().filter_map(bus_strip).collect::<Vec<_>>();

        // The group stands even with no bus in it, because the slot that makes
        // the first one lives in it. Hiding the buses hides it too: a run of
        // strips nobody asked to see should not be held open by its own slot.
        if config.show_buses || !bus_group.is_empty() {
            inner.push(html! {
                <group>
                    <h4 class="group-title">
                        <span class={classes!("icon", Group::Buses.icon())} aria-hidden="true" />
                        <span class="group-name">{self.l10n.text("mix-group-buses")}</span>
                    </h4>
                    <strips>
                        {self.page_column(ctx, Group::Buses, bus_page, all_buses.len())}
                        {for bus_group}
                        if config.show_buses && editing {
                            {self.add_strip(ctx, Add::Bus)}
                        }
                    </strips>
                </group>
            });
        }

        inner.extend(direction_strips(Direction::Output));

        // Last on the surface, because a DCA is not a stage of the signal path
        // and putting it between two that are would read as though it were.
        let dcas = self.global.dcas().borrow();
        let all_dcas = dcas
            .values()
            .filter(|d| editing || config.shows(StripKey::Dca(d.id)))
            .collect::<Vec<_>>();

        if config.show_dcas {
            let (dca_page, shown_dcas) = self.page_of(ctx, Group::Dcas, &all_dcas);

            if !shown_dcas.is_empty() || editing {
                inner.push(html! {
                    <group>
                        <h4 class="group-title">
                            <span class={classes!("icon", Group::Dcas.icon())} aria-hidden="true" />
                            <span class="group-name">{self.l10n.text("mix-group-dcas")}</span>
                        </h4>
                        <strips>
                            {self.page_column(ctx, Group::Dcas, dca_page, all_dcas.len())}
                            {for shown_dcas.iter().map(|d| self.strip(ctx, StripTarget::Dca(d.id)))}
                            if editing {
                                {self.add_strip(ctx, Add::Dca)}
                            }
                        </strips>
                    </group>
                });
            }
        }

        // Nothing but strips while the surface is locked. Which groups are on
        // show, how many at a time and what this view is called are decided
        // once and then left alone, so the row holding them appears only while
        // the surface is unlocked — the state in which the arrangement is being
        // made — rather than costing the surface a row of its height for good.
        // They were on a settings page, which meant changing what the mixer
        // shows with the mixer hidden behind the thing changing it.
        html! {
            <workspace>
                {self.edit_bar(ctx, &config)}

                <groups>
                    {inner}
                </groups>
            </workspace>
        }
    }
}

impl Mix {
    /// One strip of the surface.
    ///
    /// The whole of what a strip is told: which fader it is, which mixer it is
    /// in, and whether the connection is up. Everything else it reads and writes
    /// itself — see [`Strip`], and "Changing something from the browser" in
    /// `CLAUDE.md` for why that is the only arrangement that keeps one idea in
    /// one place.
    fn strip(&self, ctx: &Context<Self>, target: StripTarget) -> Html {
        // Keyed by the fader rather than by the section it happens to be drawn
        // in, so that giving the inputs section over to a DCA's assignments and
        // taking it back keeps the same components: those are the same strips,
        // and rebuilding them would drop every knob mid-turn.
        let key = match target {
            StripTarget::Port(_, id) => format!("port-{id}"),
            StripTarget::Send(bus, port) => format!("bus-input-{bus}-{port}"),
            StripTarget::Bus(id) => format!("bus-{id}"),
            StripTarget::Dca(id) => format!("dca-{id}"),
        };

        html! {
            <Strip
                key={key}
                {target}
                view={ctx.props().view}
                disabled={!ctx.props().ready} />
        }
    }

    /// The sends feeding one bus, drawn where the input strips would be.
    ///
    /// This is a console's "send to fader": the same hands that were on the
    /// inputs are now on what each of them is sending to the selected bus, in
    /// the same places, so the gesture is a press rather than a hunt across the
    /// surface.
    ///
    /// Locked, only routed sends are here — a send that is not routed has no
    /// fader to ride. Unlocked, *every* input is, each carrying a button that
    /// makes or breaks the route, so the surface that shows the sends is also
    /// the one they are wired up on. An unrouted input's fader is its route's
    /// default, which is what it will be the moment the button is pressed.
    fn send_strips(&self, ctx: &Context<Self>, bus: &crate::state::Bus) -> Vec<Html> {
        let editing = self.view.editing(ctx.props().view);
        let ports = self.global.ports().borrow();

        let mut sending = ports
            .values()
            .filter(|p| p.direction == Direction::Input)
            .filter(|p| editing || bus.inputs.get(&p.id).is_some_and(|input| input.enabled))
            .collect::<Vec<_>>();

        sending.sort_by_key(|p| (p.order, p.id));

        sending
            .into_iter()
            .map(|p| self.strip(ctx, StripTarget::Send(bus.id, p.id)))
            .collect()
    }

    /// The strips one DCA is riding, drawn where the input strips would be.
    ///
    /// The same gesture as a bus's sends, and the same place, but what a DCA has
    /// is membership rather than a route: there is no per-assignment fader, so
    /// what is drawn here is each strip's *own* strip, whole, with a button
    /// saying whether this DCA rides it. Riding one does not move it, which is
    /// exactly why it is safe to show the real fader — and why these are the
    /// same components the inputs column draws, rather than reduced copies of
    /// them that could offer less than the same port offers elsewhere.
    ///
    /// Only the input ports. A DCA can ride a bus too, and a bus says so on its
    /// own strip in the group below, which is where a bus already is.
    fn ride_strips(&self, ctx: &Context<Self>, dca: &crate::state::Dca) -> Vec<Html> {
        let editing = self.view.editing(ctx.props().view);
        let ports = self.global.ports().borrow();

        let mut ridden = ports
            .values()
            .filter(|p| p.direction == Direction::Input)
            .filter(|p| editing || dca.targets.contains(&api::DcaTarget::Port { id: p.id }))
            .collect::<Vec<_>>();

        ridden.sort_by_key(|p| (p.order, p.id));

        ridden
            .into_iter()
            .map(|p| self.strip(ctx, StripTarget::Port(Direction::Input, p.id)))
            .collect()
    }

    /// What this view shows, offered only while the surface is unlocked.
    ///
    /// Everything here is about the *view* rather than about the mix: a name to
    /// tell one tab from another, which runs of strips it holds, and how many of
    /// each it shows at a time. Nothing here changes a signal, which is exactly
    /// why it is behind the same lock that guards adding and removing strips.
    fn edit_bar(&self, ctx: &Context<Self>, config: &MixConfig) -> Html {
        if !self.view.editing(ctx.props().view) {
            return html!();
        }

        let link = ctx.link();
        let view = ctx.props().view;

        // One button per group rather than a hidden/shown pair. There are only
        // two states, so a pair spends twice the width to say the same thing and
        // asks which of them is lit to be read before it can be understood.
        let group = |label: &str, shown: bool, next: MixConfig| {
            let onclick = link.callback(move |_: MouseEvent| Msg::SetConfig(next.clone()));

            html! {
                <button
                    type="button"
                    class={classes!("form-toggle", shown.then_some("active"))}
                    aria-pressed={shown.to_string()}
                    {onclick}
                >
                    <span class={classes!("icon", if shown { "eye" } else { "eye-slash" })} />
                    <span>{self.l10n.text(label)}</span>
                </button>
            }
        };

        let sizes = PAGE_SIZES.iter().map(|&size| {
            let label = if size == PAGE_ALL {
                self.l10n.text("mixer-page-all")
            } else {
                size.to_string()
            };

            let next = MixConfig {
                page_size: size,
                ..config.clone()
            };

            let onclick = link.callback(move |_: MouseEvent| Msg::SetConfig(next.clone()));

            html! {
                <button
                    type="button"
                    data-test={format!("page-size-{size}")}
                    class={classes!("form-toggle", (config.page_size == size).then_some("active"))}
                    aria-pressed={(config.page_size == size).to_string()}
                    {onclick}
                >
                    {label}
                </button>
            }
        });

        // The name is the tab's, so it commits as it is typed rather than on a
        // button: a tab that is only renamed once the field is left is one that
        // still says the old thing while it is being read.
        let oninput = {
            let config = config.clone();

            link.callback(move |e: InputEvent| {
                let input: HtmlInputElement = e.target_unchecked_into();

                Msg::SetConfig(MixConfig {
                    name: input.value(),
                    ..config.clone()
                })
            })
        };

        html! {
            <mix-edit-bar>
                <input
                    class="input-text"
                    data-test="mix-name"
                    type="text"
                    placeholder={self.view.name_of(view, &self.l10n)}
                    value={config.name.clone()}
                    title={self.l10n.text("mix-name-hint")}
                    {oninput} />

                <span class="segmented">
                    {group("mix-group-inputs", config.show_inputs, MixConfig {
                        show_inputs: !config.show_inputs,
                        ..config.clone()
                    })}
                    {group("mix-group-buses", config.show_buses, MixConfig {
                        show_buses: !config.show_buses,
                        ..config.clone()
                    })}
                    {group("mix-group-outputs", config.show_outputs, MixConfig {
                        show_outputs: !config.show_outputs,
                        ..config.clone()
                    })}
                    {group("mix-group-dcas", config.show_dcas, MixConfig {
                        show_dcas: !config.show_dcas,
                        ..config.clone()
                    })}
                </span>

                <span class="segmented" title={self.l10n.text("mixer-page-size-hint")}>
                    { for sizes }
                </span>
            </mix-edit-bar>
        }
    }

    /// How far `source` has to move to land in the last place on `page`.
    ///
    /// Dropping on a page is "put this at the end of it", and everything
    /// between here and there shifting up to make room is what a plain signed
    /// move already does — a strip is taken out of the run before it is put
    /// back in, so the last place on a page is the same index whichever side
    /// the strip is coming from.
    ///
    /// The run is the whole of the group rather than what is on screen. That is
    /// only true because a strip can be dragged only while the surface is
    /// unlocked, and an unlocked surface hides none of them.
    fn distance_to_page(
        &self,
        ctx: &Context<Self>,
        group: Group,
        page: usize,
        source: StripKey,
    ) -> Option<i32> {
        let config = self.view.config(ctx.props().view);
        let (_, end) = config.page_range(page, group.run_len(&self.global));

        let target = i32::try_from(end.checked_sub(1)?).ok()?;
        let source = i32::try_from(source.index(&self.global)?).ok()?;
        Some(target - source)
    }

    /// The empty slot at the end of a run of strips, standing where the next one
    /// would, which adds one when it is pressed.
    ///
    /// Ports and buses are made and unmade from the surface they are used on
    /// rather than from pages of their own, so this is the only place either
    /// happens.
    fn add_strip(&self, ctx: &Context<Self>, what: Add) -> Html {
        let onclick = ctx.link().callback(move |_: MouseEvent| match what {
            Add::Port(direction) => Msg::AddPort(direction),
            Add::Bus => Msg::AddBus,
            Add::Dca => Msg::AddDca,
        });

        let title = match what {
            Add::Port(direction) => self.l10n.msg(
                "mix-add-port-hint",
                &args([("direction", direction.port_name())]),
            ),
            Add::Bus => self.l10n.text("mix-add-bus-hint"),
            Add::Dca => self.l10n.text("mix-add-dca-hint"),
        };

        // The group's heading already says what this run holds, so the slot only
        // has to say what pressing it does.
        html! {
            <add-strip data-test={match what {
                Add::Port(Direction::Input) => "add-input",
                Add::Port(Direction::Output) => "add-output",
                Add::Bus => "add-bus",
                Add::Dca => "add-dca",
            }} {title} {onclick}>
                <span class="icon plus" />
                <span>{self.l10n.text("mix-add")}</span>
            </add-strip>
        }
    }

    /// The page of a group that is on screen, and the strips it holds.
    ///
    /// The page is clamped rather than corrected: strips come and go without
    /// anyone turning a page, and a group that has shrunk past where you were
    /// looking should show its last page, not nothing at all.
    fn page_of<'a, T>(&self, ctx: &Context<Self>, group: Group, all: &'a [T]) -> (usize, &'a [T]) {
        let config = self.view.config(ctx.props().view);
        let page = self
            .pages
            .get(&group)
            .copied()
            .unwrap_or(0)
            .min(config.pages(all.len()) - 1);

        let (start, end) = config.page_range(page, all.len());
        (page, &all[start..end])
    }

    /// The pages of a group, standing where its first strip would, or nothing
    /// at all when the group fits on one page.
    ///
    /// A button names the strips on its page rather than its own number,
    /// because a surface is read by where a strip is and not by how the run
    /// happens to have been cut. It is also where a strip is dropped to send it
    /// to the end of that page, which is the only way to move one onto a page
    /// that is not on screen — the chevrons this replaces meant carrying a
    /// strip to the edge, turning the page, and picking it up again.
    ///
    /// Turning a page is not arranging anything, so the column is here whether
    /// or not the surface is unlocked. Only the dropping is behind the lock,
    /// which costs nothing, since that is also the only state a strip can be
    /// picked up in.
    fn page_column(&self, ctx: &Context<Self>, group: Group, page: usize, total: usize) -> Html {
        let config = self.view.config(ctx.props().view);
        let pages = config.pages(total);

        if pages <= 1 {
            return Html::default();
        }

        let link = ctx.link();
        let editing = self.view.editing(ctx.props().view);

        let button = |to: usize| {
            let (from, until) = config.page_label(to, total)?;

            let onclick = link.callback(move |_: MouseEvent| Msg::SetPage(group, to));

            let mut title = self
                .l10n
                .msg("mix-page-hint", &args([("from", from), ("to", until)]));

            if editing {
                title.push_str(&self.l10n.text("mix-page-drop"));
            }

            let (ondragover, ondragleave, ondrop) = if editing {
                let ondragover = link.callback(move |event: DragEvent| {
                    // Without this the browser refuses the drop outright.
                    event.prevent_default();
                    event.stop_propagation();

                    if let Some(transfer) = event.data_transfer() {
                        transfer.set_drop_effect("move");
                    }

                    Msg::DragOverPage(group, to)
                });

                let ondragleave = link.callback(move |_: DragEvent| Msg::DragLeavePage(group, to));

                let ondrop = link.callback(move |event: DragEvent| {
                    event.prevent_default();
                    event.stop_propagation();
                    Msg::DropOnPage(group, to)
                });

                (Some(ondragover), Some(ondragleave), Some(ondrop))
            } else {
                (None, None, None)
            };

            let active = to == page;

            // One line and one text: a range broken across two of them reads as
            // two separate numbers. The square is sized from this rather than
            // the other way round; see `page` in the stylesheet. A page holding
            // one strip is one number, because `9-9` says twice what `9` does.
            let label = if from == until {
                from.to_string()
            } else {
                format!("{from}–{until}")
            };

            Some(html! {
                <page
                    key={to}
                    data-test="mix-page"
                    class={classes!(
                        active.then_some("active"),
                        (self.view.landing() == Some(Landing::Page(group, to))).then_some("target"),
                    )}
                    aria-current={active.then_some("true")}
                    {title}
                    {onclick}
                    {ondragover}
                    {ondragleave}
                    {ondrop}
                >
                    {label}
                </page>
            })
        };

        html! {
            <pages>
                {for (0..pages).filter_map(button)}
            </pages>
        }
    }
}
