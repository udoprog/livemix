use api::{Direction, Kind, PortId, Signal};
use musli_web::web03::prelude::*;
use wasm_bindgen::UnwrapThrowExt;
use yew::prelude::*;
use yew::virtual_dom::VList;

use crate::Global;
use crate::components::mix_view::{PAGE_ALL, PAGE_SIZES};
use crate::components::{
    ColorInput, Feeding, Flow, Group, Landing, MixConfig, MixView, MixViewId, Strip, StripKey,
    StripTarget, TextInput,
};
use crate::l10n::{L10n, args};
use crate::state::{Change, Listener, Port};
use crate::ui::ContextMenu;

/// What an empty slot at the end of a run of strips adds when pressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Add {
    Port(Direction),
    Bus,
    Dca,
}

impl Add {
    /// Whether this is something that can carry either signal.
    ///
    /// A DCA is not: it carries nothing at all, and a MIDI one would be a fader
    /// over notes twice removed. So it gets no menu and its press stays a press.
    fn has_signal(self) -> bool {
        matches!(self, Add::Port(_) | Add::Bus)
    }

    /// Make one of these, carrying `signal`.
    fn message(self, signal: Signal) -> Msg {
        match self {
            Add::Port(direction) => Msg::AddPort(direction, signal),
            Add::Bus => Msg::AddBus(signal),
            Add::Dca => Msg::AddDca,
        }
    }

    /// Whether a *control* one of these is a thing to offer.
    ///
    /// Only a port. A control port is where a surface meets the graph, and a
    /// bus is a mix rather than a place in the graph at all — so there is
    /// nothing for a surface to be patched into on one.
    fn control_direction(self) -> Option<Direction> {
        match self {
            Add::Port(direction) => Some(direction),
            Add::Bus | Add::Dca => None,
        }
    }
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
    /// Set this mixer's colour, or [`api::Color::EMPTY`] to put it back to the
    /// one its identifier gives it. Its own message rather than a `SetConfig`
    /// carrying a colour, so the picker's clear button means the same thing here
    /// as it does in the windows menu — both land on `MixView::set_color`.
    SetColor(api::Color),
    /// Add a port to one side of the surface, with a default configuration.
    AddPort(Direction, Signal),
    /// Add a bus, with a default configuration.
    AddBus(Signal),
    /// Add a DCA. It carries no signal, so there is no layout to choose.
    AddDca,
    /// Put the menu asking which signal to make up where the pointer is, or take
    /// it down.
    ///
    /// A right-click on the slot that adds one, which is where the hand already
    /// is when the question comes up. The press itself still adds an audio
    /// channel, because that is what nearly every press means — the same
    /// arrangement the transport's grid menu has: the press for the usual thing,
    /// the right-click for the choice.
    AddMenu(Option<(f64, f64, Add)>),
    /// Make a control port on the way in, or a feedback port on the way out.
    ///
    /// Its own message rather than a third `Signal`, because it is not one: a
    /// control port carries MIDI like any other MIDI port and what makes it one
    /// is a *setting*, asked for in the same request so the port is never
    /// briefly a plain channel. See `api::AddPortRequest::control`.
    AddControlPort(Direction),
    /// A strip was carried over one of a group's pages, off it again, or
    /// released on it, which sends it to the end of that page.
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
    /// of those is persisted (the surface comes back the way it was left) and
    /// because the strips read the rest of it for themselves. All of it is asked
    /// by `ctx.props().view`: this component is one mixer, and no answer is the
    /// same for the tab beside it.
    view: MixView,
    _view_handle: ContextHandle<MixView>,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
    /// Where the "which signal" menu was asked for, and what it would make.
    ///
    /// `None` while it is down, which is nearly always: adding a channel is a
    /// press, and this is only the answer for the press that wanted the other
    /// kind. See [`Msg::AddMenu`].
    add_at: Option<(f64, f64, Add)>,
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
        // them being reordered. Nothing else in the model redraws it, not even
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

        // **A mixer on screen is a mixer.** Every other one is written down by
        // the press that made it; the mixer the shipped arrangement puts up is
        // drawn from `DecodedLayout`'s default and has never been written down
        // at all, so without this it is the one mixer the windows menu could not
        // offer and the one `WindowManager::prune` would read as unmade. Does
        // nothing for a mixer that already has a row, which is every other one.
        view.ensure(ctx.props().view);

        Self {
            global,
            _global_handle,
            _ports,
            _order,
            _buses,
            _dcas,
            add_at: None,
            view,
            _view_handle,
            l10n,
            _l10n_handle,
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
            Msg::SetColor(color) => {
                self.view.set_color(ctx.props().view, color);
                false
            }
            // Written to the view like every other thing this surface shows, and
            // so redrawn by the context coming back rather than from here. A
            // page turned on one screen is turned on every screen looking
            // through the same session.
            Msg::SetPage(group, page) => {
                self.view.set_page(ctx.props().view, group, page);
                false
            }
            // The server names what it creates: it is what knows which names are
            // already taken. Everything else about a new port or bus is set
            // afterwards, from its own strip.
            Msg::AddPort(direction, signal) => {
                self.global.add_port(direction, Kind::Mono, signal);
                self.add_at = None;
                true
            }
            Msg::AddControlPort(direction) => {
                self.global.add_control_port(direction);
                self.add_at = None;
                true
            }
            Msg::AddBus(signal) => {
                // A bus is a mix, and a mix is stereo unless there is a reason
                // for it not to be — and a MIDI one always is: a sequence has no
                // channel layout, which the server holds it to anyway.
                self.global.add_bus(Kind::Stereo, signal);
                self.add_at = None;
                true
            }
            Msg::AddMenu(at) => {
                self.add_at = at;
                true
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
                // offer, so it is refused here rather than sent as a move of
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
                    // **Every channel is between two sets of strips**, and this
                    // is either of them: what feeds it, or what it feeds. The
                    // four cases below are the four the model actually has —
                    // an input port only sends, an output port only receives,
                    // and a bus does both, because a bus is what a mix is.
                    Feeding::Routes(key, flow) => {
                        let (name, icon) = self.route_head(key)?;

                        let title = self.l10n.msg(
                            match flow {
                                Flow::Receives => "mix-group-receives",
                                Flow::Sends => "mix-group-sends",
                            },
                            &args([("name", name.as_str())]),
                        );

                        Some((title, icon, self.route_strips(ctx, key, flow)))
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
                // **A control port is not a channel of this side.** It has a
                // run of its own, folded away by default, because nothing it
                // carries is mixed — so it is not a stage of the signal path
                // somebody reads across this surface. See `Group::Control`.
                .filter(|p| !p.control_port)
                .filter(|p| editing || config.shows(StripKey::Port(direction, p.id)))
                .collect::<Vec<_>>();

            // A side of the graph with nothing on it is a title and an empty run
            // of strips, which says only that livemix has a word for the thing
            // that is not there. Unlocked it stays, because the slot that makes
            // the first port lives in it, the same reason the buses group is
            // held open by its own slot.
            if of_direction.is_empty() && !editing {
                return None;
            }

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

        // A bus is one strip here, and only one: the strips either side of it
        // are shown where the inputs are, not beside it. See `Feeding`.
        //
        // A bus whose routes are on show used to be forced into this group
        // whatever the toggle said, so that the run had the channel it belonged
        // to somewhere on screen. It is drawn at the *head of that run* now
        // (`Mix::subject_strip`), which is the one place that works for a port
        // as well — so forcing it here would be the same bus twice.
        let bus_strip = |bus: &&crate::state::Bus| -> Option<Html> {
            let bus_id = bus.id;

            if !config.show_buses {
                return None;
            }

            // Hidden in this view, and the surface locked: nothing to draw.
            if !editing && !config.shows(StripKey::Bus(bus_id)) {
                return None;
            }

            Some(self.strip(ctx, StripTarget::Bus(bus_id)))
        };

        let mut inner = VList::default();
        inner.extend(direction_strips(Direction::Input));

        // **A mixer given over to a run of routes is that run and nothing
        // else.**
        //
        // The run stands where the inputs would, and the rest of the desk used
        // to stand beside it — so a window opened to answer "what does this
        // channel feed" came up holding the buses, the outputs and the DCAs as
        // well, each with the slot that makes another one. Adding a bus from
        // inside a question about routing is not a thing anybody meant to do,
        // and the groups around the answer are the answer's competition.
        //
        // The desk is one press away and always is: it is the mixer this was
        // opened from.
        if feeding.is_some() {
            return html! {
                <workspace>
                    <groups>{inner}</groups>
                </workspace>
            };
        }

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

        // **The surfaces patched into this desk, folded away unless asked
        // for.** After the DCAs and last of all, for a stronger form of the
        // reason the DCAs are last: a DCA at least rides the signal path, where
        // a control port is no part of it at all — it is patched, and the
        // routing matrix is where it is worked on. This is where it can be
        // looked at.
        //
        // **Both directions in one run**, unlike every other port group: a
        // control port and the feedback port that answers for it are two halves
        // of one conversation with one surface, and putting the ear at one end
        // of the surface and the mouth at the other would split a keyboard in
        // two.
        if config.show_control {
            let ports = self.global.ports().borrow();

            let all_control = ports
                .values()
                .filter(|p| p.control_port)
                .filter(|p| editing || config.shows(StripKey::Port(p.direction, p.id)))
                .collect::<Vec<_>>();

            let (control_page, shown_control) = self.page_of(ctx, Group::Control, &all_control);

            if !shown_control.is_empty() || editing {
                inner.push(html! {
                    <group>
                        <h4 class="group-title">
                            <span
                                class={classes!("icon", Group::Control.icon())}
                                aria-hidden="true"
                            />
                            <span class="group-name">{self.l10n.text("mix-group-control")}</span>
                        </h4>
                        <strips>
                            {self.page_column(ctx, Group::Control, control_page, all_control.len())}
                            {for shown_control.iter().map(|p| {
                                self.strip(ctx, StripTarget::Port(p.direction, p.id))
                            })}
                        </strips>
                    </group>
                });
            }
        }

        // Last of the mixed groups, because a DCA is not a stage of the signal
        // path and putting it between two that are would read as though it were.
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
        // the surface is unlocked (the state in which the arrangement is being
        // made) rather than costing the surface a row of its height for good.
        // They were on a settings page, which meant changing what the mixer
        // shows with the mixer hidden behind the thing changing it.
        html! {
            <workspace>
                {self.edit_bar(ctx, &config)}

                <groups>
                    {inner}
                </groups>

                {self.add_menu(ctx)}
            </workspace>
        }
    }
}

impl Mix {
    /// Which signal the channel about to be made carries, asked only when
    /// somebody asks.
    ///
    /// **The press is the answer nearly every time**, so the choice is a
    /// right-click on the slot rather than a step in front of it: a desk is
    /// mostly audio, and a dialog between "add a channel" and a channel would be
    /// paid for by every press to serve the rare one. The same arrangement the
    /// transport's grid menu has.
    ///
    /// Opened where the pointer is, because it was asked for by pointing.
    fn add_menu(&self, ctx: &Context<Self>) -> Html {
        let Some((x, y, what)) = self.add_at else {
            return Html::default();
        };

        let link = ctx.link();

        html! {
            <ContextMenu
                icon="plus"
                prompt={self.l10n.text("mix-add-signal")}
                at={(x, y)}
                on_close={link.callback(|()| Msg::AddMenu(None))}
            >
                <div class="control-menu-group segmented" data-test="add-signal">
                    <button
                        class="btn"
                        data-test="add-signal-audio"
                        onclick={link.callback(move |_: MouseEvent| what.message(Signal::Audio))}
                    >
                        {self.l10n.text("mix-add-signal-audio")}
                    </button>

                    <button
                        class="btn"
                        data-test="add-signal-midi"
                        onclick={link.callback(move |_: MouseEvent| what.message(Signal::Midi))}
                    >
                        {self.l10n.text("mix-add-signal-midi")}
                    </button>

                    // **The third answer, and it is one option rather than
                    // two.** A control port on the way in and a feedback port
                    // on the way out are the two halves of one conversation, so
                    // which of them a press makes is decided by the side it was
                    // pressed on — the same way the audio and MIDI answers
                    // beside it make an input or an output without being asked.
                    if let Some(direction) = what.control_direction() {
                        <button
                            class="btn"
                            data-test="add-signal-control"
                            onclick={link.callback(move |_: MouseEvent| Msg::AddControlPort(direction))}
                        >
                            {self.l10n.text(match direction {
                                Direction::Input => "mix-add-signal-control",
                                Direction::Output => "mix-add-signal-feedback",
                            })}
                        </button>
                    }
                </div>
            </ContextMenu>
        }
    }

    /// One strip of the surface.
    ///
    /// The whole of what a strip is told: which fader it is, which mixer it is
    /// in, and whether the connection is up. Everything else it reads and writes
    /// itself; see [`Strip`], and "Changing something from the browser" in
    /// `AGENTS.md` for why that is the only arrangement that keeps one idea in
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
            // The route rather than the direction it is read in: the same link
            // seen from either end is the same link, and a key that carried the
            // flow would rebuild every strip when a section changed direction —
            // which is exactly the run that has just been replaced anyway.
            StripTarget::BusOut(bus, port, _) => format!("bus-output-{bus}-{port}"),
            StripTarget::Direct(from, to, _) => format!("direct-{from}-{to}"),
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
    /// Locked, only routed sends are here: a send that is not routed has no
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

    /// What the section is named after, and the picture that stands with it:
    /// the strip whose routes are on show, or `None` where that strip is gone.
    ///
    /// A strip that has been removed answers `None` and the section goes back to
    /// being the inputs, rather than the inputs disappearing along with the bus
    /// somebody removed: what a mixer is given over to is *stored*, so it
    /// outlives the thing it names.
    fn route_head(&self, key: StripKey) -> Option<(String, &'static str)> {
        Some(match key {
            StripKey::Port(direction, id) => {
                let ports = self.global.ports().borrow();
                (ports.get(&id)?.name.clone(), Group::Ports(direction).icon())
            }
            StripKey::Bus(id) => {
                let buses = self.global.buses().borrow();
                (buses.get(&id)?.name.clone(), Group::Buses.icon())
            }
            // A DCA is never a route; see `Feeding`.
            StripKey::Dca(_) => return None,
        })
    }

    /// The strip a route section is *about*, drawn at the head of its own run.
    ///
    /// **A run of routes is unreadable without the channel they belong to**, and
    /// the head of the run is the one place that works for all four of them: a
    /// bus can be drawn in the buses group below (which is where it used to be),
    /// but an input port cannot be drawn among the inputs, because the inputs
    /// section is the very one given over. One rule, one place, and it reads the
    /// way a desk does — the channel, then what it feeds.
    ///
    /// It is that strip *whole*, exactly as a strip in a DCA's assignments is:
    /// the fader is the one on the surface, so there is nothing to be gained by
    /// drawing a reduced copy that offers less than the same channel offers one
    /// window over.
    fn subject_strip(&self, ctx: &Context<Self>, key: StripKey) -> Option<Html> {
        Some(match key {
            StripKey::Port(direction, id) => self.strip(ctx, StripTarget::Port(direction, id)),
            StripKey::Bus(id) => self.strip(ctx, StripTarget::Bus(id)),
            // A DCA is never a route; see `Feeding`.
            StripKey::Dca(_) => return None,
        })
    }

    /// The strips on the other end of one strip's routes, drawn where the input
    /// strips would be.
    ///
    /// **Locked, only what is actually wired is drawn; unlocked, everything that
    /// could be**, each carrying the link button that makes or breaks it at
    /// `ChannelMap::AUTO` — which is the rule the sends have always followed,
    /// applied to the other three directions.
    ///
    /// The run opens with the strip it is about ([`Self::subject_strip`]).
    fn route_strips(&self, ctx: &Context<Self>, key: StripKey, flow: Flow) -> Vec<Html> {
        let mut out = self.subject_strip(ctx, key).into_iter().collect::<Vec<_>>();
        out.extend(self.route_far_strips(ctx, key, flow));
        out
    }

    /// The far end of each of one strip's routes, which is the run itself.
    fn route_far_strips(&self, ctx: &Context<Self>, key: StripKey, flow: Flow) -> Vec<Html> {
        match (key, flow) {
            // A bus's receives: the sends summed into it, each its own fader.
            // The one direction with a level of its own, which is why it has
            // always been the one this section could show.
            (StripKey::Bus(bus_id), Flow::Receives) => {
                let buses = self.global.buses().borrow();

                let Some(bus) = buses.get(&bus_id) else {
                    return Vec::new();
                };

                self.send_strips(ctx, bus)
            }
            // A bus's sends: the output ports the finished mix is delivered to.
            (StripKey::Bus(bus_id), Flow::Sends) => {
                let buses = self.global.buses().borrow();

                let Some(bus) = buses.get(&bus_id) else {
                    return Vec::new();
                };

                self.port_strips(ctx, Direction::Output, |to| {
                    !bus.output_delivery(to)
                        .is_empty(bus.kind.channels(), to.kind.channels())
                })
                .into_iter()
                .map(|id| self.strip(ctx, StripTarget::BusOut(bus_id, id, flow)))
                .collect()
            }
            // An input port's sends: the buses it feeds, and the outputs it
            // feeds directly. Two runs, in signal order — through the mix first,
            // and straight out after it.
            (StripKey::Port(Direction::Input, from_id), Flow::Sends) => {
                let editing = self.view.editing(ctx.props().view);
                let buses = self.global.buses().borrow();
                let ports = self.global.ports().borrow();

                let Some(from) = ports.get(&from_id) else {
                    return Vec::new();
                };

                let mut into = buses
                    .values()
                    .filter(|b| {
                        editing
                            || !b
                                .input_delivery(from)
                                .is_empty(from.kind.channels(), b.kind.channels())
                    })
                    .map(|b| (b.order, b.id))
                    .collect::<Vec<_>>();

                into.sort();

                let mut out = into
                    .into_iter()
                    .map(|(_, bus_id)| self.strip(ctx, StripTarget::Send(bus_id, from_id)))
                    .collect::<Vec<_>>();

                out.extend(
                    self.port_strips(ctx, Direction::Output, |to| {
                        !from
                            .direct_delivery(to)
                            .is_empty(from.kind.channels(), to.kind.channels())
                    })
                    .into_iter()
                    .map(|to_id| self.strip(ctx, StripTarget::Direct(from_id, to_id, flow))),
                );

                out
            }
            // An output port's receives: the buses delivered into it, and the
            // inputs delivered into it directly. The same two runs read the
            // other way round.
            (StripKey::Port(Direction::Output, to_id), Flow::Receives) => {
                let editing = self.view.editing(ctx.props().view);
                let buses = self.global.buses().borrow();
                let ports = self.global.ports().borrow();

                let Some(to) = ports.get(&to_id) else {
                    return Vec::new();
                };

                let mut from_buses = buses
                    .values()
                    .filter(|b| {
                        editing
                            || !b
                                .output_delivery(to)
                                .is_empty(b.kind.channels(), to.kind.channels())
                    })
                    .map(|b| (b.order, b.id))
                    .collect::<Vec<_>>();

                from_buses.sort();

                let mut out = from_buses
                    .into_iter()
                    .map(|(_, bus_id)| self.strip(ctx, StripTarget::BusOut(bus_id, to_id, flow)))
                    .collect::<Vec<_>>();

                out.extend(
                    self.port_strips(ctx, Direction::Input, |from| {
                        !from
                            .direct_delivery(to)
                            .is_empty(from.kind.channels(), to.kind.channels())
                    })
                    .into_iter()
                    .map(|from_id| self.strip(ctx, StripTarget::Direct(from_id, to_id, flow))),
                );

                out
            }
            // The two directions the model has no answer for: what feeds an
            // input port and what an output port feeds are both the *graph*,
            // which the patchbay shows. The button that would ask is not drawn
            // on those strips, so this is only reached from a stored view.
            _ => Vec::new(),
        }
    }

    /// The ports of one side, in surface order, filtered to those that are wired
    /// while the surface is locked and all of them while it is not.
    ///
    /// Said once because all four of the runs above need it and the rule is the
    /// same for every one of them: locked, a route section is what is *there*;
    /// unlocked, it is everything that could be, so the link beside each is what
    /// makes it.
    fn port_strips(
        &self,
        ctx: &Context<Self>,
        direction: Direction,
        wired: impl Fn(&Port) -> bool,
    ) -> Vec<PortId> {
        let editing = self.view.editing(ctx.props().view);
        let ports = self.global.ports().borrow();

        let mut of_direction = ports
            .values()
            .filter(|p| p.direction == direction)
            .filter(|p| editing || wired(p))
            .map(|p| (p.order, p.id))
            .collect::<Vec<_>>();

        of_direction.sort();
        of_direction.into_iter().map(|(_, id)| id).collect()
    }

    /// The strips one DCA is riding, drawn where the input strips would be.
    ///
    /// The same gesture as a bus's sends, and the same place, but what a DCA has
    /// is membership rather than a route: there is no per-assignment fader, so
    /// what is drawn here is each strip's *own* strip, whole, with a button
    /// saying whether this DCA rides it. Riding one does not move it, which is
    /// exactly why it is safe to show the real fader, and why these are the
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

        // **A mixer given over to a run of routes has nothing here to say.**
        // Every control on this bar is about which strips a *view* holds — what
        // it is called, which groups it shows, how many at a time — and a routes
        // mixer holds neither a name worth having nor a choice about what is in
        // it: what it shows is what the channel it is about can be fed by or
        // feeds, all of it, which is the whole of why it was opened. Unlocking
        // one still means something (it is what puts the link button on every
        // route that could be wired); the bar is simply not what it means.
        if self.view.feeding(ctx.props().view).is_some() {
            return html!();
        }

        let link = ctx.link();
        let view = ctx.props().view;

        // One button per group rather than a hidden/shown pair. There are only
        // two states, so a pair spends twice the width to say the same thing and
        // asks which of them is lit to be read before it can be understood.
        // Found by the key its label is drawn from, which is what a browser test
        // can name without knowing the reader's language.
        let group = |label: &'static str, shown: bool, next: MixConfig| {
            let onclick = link.callback(move |_: MouseEvent| Msg::SetConfig(next.clone()));

            html! {
                <button
                    type="button"
                    class={classes!("form-toggle", shown.then_some("active"))}
                    data-test={label}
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
                self.l10n.text("mix-page-all")
            } else {
                AttrValue::from(size.to_string())
            };

            // Every run goes back to its first page with it; see
            // `MixConfig::with_page_size`.
            let next = config.with_page_size(size);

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

            link.callback(move |name: String| {
                Msg::SetConfig(MixConfig {
                    name,
                    ..config.clone()
                })
            })
        };

        let onreset = {
            let config = config.clone();

            link.callback(move |()| {
                Msg::SetConfig(MixConfig {
                    name: String::new(),
                    ..config.clone()
                })
            })
        };

        html! {
            <mix-edit-bar>
                // **Beside the name, because it is the other half of the same
                // question.** What a mixer is called and what colour it is are
                // both how it is picked out of a run of them — in the windows
                // menu and on the row of tabs — and the colour is the half that
                // works before anybody has typed anything, which is the case
                // that wanted fixing. The surface's own bar says this the same
                // way, one square along.
                //
                // Opened on the colour the mixer already has (`auto`), so the
                // picker starts from what is on screen rather than from black;
                // clearing puts it back to the one its identifier gives it.
                <ColorInput
                    value={self.view.chosen_color(view)}
                    auto={self.view.color_of(view)}
                    title={self.l10n.text("mix-color")}
                    onchange={link.callback(Msg::SetColor)} />

                // The way back to no name of its own is joined to the field, as
                // it is on every other field that has a default to fall back to:
                // the mixer is then called after nothing but its colour again,
                // which is what the placeholder is already showing.
                <TextInput
                    test="mix-name"
                    placeholder={self.view.name_of(view, &self.l10n)}
                    value={config.name.clone()}
                    title={self.l10n.text("mix-name-hint")}
                    reset_title={self.l10n.text("mix-name-reset")}
                    {onreset}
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
                    // Last on the bar for the reason its run is last on the
                    // surface, and the one group here that starts off.
                    {group("mix-group-control", config.show_control, MixConfig {
                        show_control: !config.show_control,
                        ..config.clone()
                    })}
                </span>

                <span class="segmented" title={self.l10n.text("mix-page-size-hint")}>
                    { for sizes }
                </span>
            </mix-edit-bar>
        }
    }

    /// How far `source` has to move to land in the last place on `page`.
    ///
    /// Dropping on a page is "put this at the end of it", and everything
    /// between here and there shifting up to make room is what a plain signed
    /// move already does: a strip is taken out of the run before it is put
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
        // The press makes an audio channel, because that is what nearly every
        // press means. The other kind is a right-click away; see `Msg::AddMenu`.
        let onclick = ctx
            .link()
            .callback(move |_: MouseEvent| what.message(Signal::Audio));

        let oncontextmenu = what.has_signal().then(|| {
            ctx.link().callback(move |e: MouseEvent| {
                e.prevent_default();
                Msg::AddMenu(Some((e.client_x() as f64, e.client_y() as f64, what)))
            })
        });

        let title = match what {
            Add::Port(direction) => AttrValue::from(self.l10n.msg(
                "mix-add-port-hint",
                &args([("direction", direction.port_name())]),
            )),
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
            }} {title} {onclick} {oncontextmenu}>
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
        let page = config.page(group).min(config.pages(all.len()) - 1);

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
    /// that is not on screen; the chevrons this replaces meant carrying a
    /// strip to the edge, turning the page, and picking it up again.
    ///
    /// Neither turning a page nor dropping onto one is behind the edit lock,
    /// for the same reason the drag itself is not: where a strip stands is not
    /// what a *view* holds.
    fn page_column(&self, ctx: &Context<Self>, group: Group, page: usize, total: usize) -> Html {
        let config = self.view.config(ctx.props().view);
        let pages = config.pages(total);

        if pages <= 1 {
            return Html::default();
        }

        let link = ctx.link();

        let button = |to: usize| {
            let (from, until) = config.page_label(to, total)?;

            let onclick = link.callback(move |_: MouseEvent| Msg::SetPage(group, to));

            let mut title = self
                .l10n
                .msg("mix-page-hint", &args([("from", from), ("to", until)]));

            // A page is a drop target whenever a strip can be dragged, which is
            // always: what is behind the lock is what a *view* holds, not the
            // order the strips in it stand in.
            title.push_str(&self.l10n.text("mix-page-drop"));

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

            let active = to == page;

            // One line and one text: a range broken across two of them reads as
            // two separate numbers. The square is sized from this rather than
            // the other way round; see `page` in the stylesheet. A page holding
            // one strip is one number, because `9-9` says twice what `9` does.
            let label = if from == until {
                from.to_string()
            } else {
                format!("{from}-{until}")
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
