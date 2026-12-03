use api::{Direction, Kind, PortId, Signal};
use musli_web::web03::prelude::*;

use sockel::{Align, ClusterProps, Gap, Justify, PanelGround, stack};
use web_sys::HtmlInputElement;
use yew::prelude::*;
use yew::virtual_dom::VList;

use crate::Global;
use crate::class;
use crate::components::mix_view::{PAGE_ALL, PAGE_SIZES};
use crate::components::{
    BarHost, Choice, ChoiceBar, ConfigStrip, ExportDesk, Feeding, FilterBar, Flow, Group,
    ImportDesk, Landing, MixConfig, MixView, MixViewId, RelatedItem, RelatedToolbar, Strip,
    StripKey, StripTarget, Toggle, chip, controllers,
};
use crate::ctx::link_ctx;
use crate::l10n::{Phrases, args};
use crate::state::{Change, Listener, Port};
use crate::ui::{ContextMenu, MenuRow, press};
use api::Style;

/// What an empty slot at the end of a run of strips adds when pressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Add {
    Port(Direction),
    Bus,
    Dca,
}

impl Add {
    /// Whether this is something that can carry either signal.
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
}

pub(crate) enum Msg {
    Redraw,
    SetMixView(MixView),
    SetL10n(Phrases),
    SetPage(Group, usize),
    SetConfig(MixConfig),
    AddPort(Direction, Signal),
    AddBus(Signal),
    AddDca,
    AddMenu(Option<(f64, f64, Add)>),
    ViewMenu(bool),
    FileMenu(bool),
    Export(bool),
    ChooseImport,
    ImportPicked,
    ImportRead(Option<String>),
    CloseImport,
    DragOverPage(Group, usize),
    DragLeavePage(Group, usize),
    DropOnPage(Group, usize),
    ClearFeeding,
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    pub(crate) view: MixViewId,
    /// The place the window's chrome leaves for this page's menus, inside the
    /// one band it draws above the page. Held by the window manager, which
    /// alone owns that band. Empty where this page is not standing in a
    /// window, and the row then draws a band of its own.
    #[prop_or_default]
    pub(crate) menus: BarHost,
    pub(crate) ready: bool,
    pub(crate) onwebsocketerror: Callback<ws::Error>,
    /// Opens this mixer's settings window. Owned by the window manager, which
    /// alone knows where that window lives.
    #[prop_or_default]
    pub(crate) onsettings: Callback<()>,
}

pub(crate) struct Mix {
    global: Global,
    _global_handle: Option<ContextHandle<Global>>,
    _ports: Listener<Change<api::PortId>>,
    _order: Listener<()>,
    _buses: Listener<Change<api::BusId>>,
    _dcas: Listener<Change<api::DcaId>>,
    view: MixView,
    _view_handle: Option<ContextHandle<MixView>>,
    l10n: Phrases,
    _l10n_handle: Option<ContextHandle<Phrases>>,
    add_at: Option<(f64, f64, Add)>,
    view_menu: bool,
    view_ref: NodeRef,
    file_menu: bool,
    file_ref: NodeRef,
    exporting: bool,
    import_input: NodeRef,
    /// The text of the file chosen to import, while its dialog is open; the
    /// inner `None` where it could not be read.
    importing: Option<Option<AttrValue>>,
    /// Files read so far, keying the import dialog so another file starts it
    /// afresh.
    import_reads: u32,
    showing: Option<crate::e2e::Showing>,
}

impl Component for Mix {
    type Message = Msg;
    type Properties = Props;

    #[inline]
    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = link_ctx::<Self, Global>(ctx.link(), Callback::noop());

        let link = ctx.link();

        let _ports = global.on_ports(link.callback(|_| Msg::Redraw));
        let _order = global.on_order(link.callback(|()| Msg::Redraw));
        let _buses = global.on_buses(link.callback(|_| Msg::Redraw));
        let _dcas = global.on_dcas(link.callback(|_| Msg::Redraw));

        let (view, _view_handle) = link_ctx(ctx.link(), ctx.link().callback(Msg::SetMixView));

        let (l10n, _l10n_handle) = link_ctx(ctx.link(), ctx.link().callback(Msg::SetL10n));

        view.ensure(ctx.props().view);

        Self {
            global,
            _global_handle,
            _ports,
            _order,
            _buses,
            _dcas,
            add_at: None,
            view_menu: false,
            view_ref: NodeRef::default(),
            file_menu: false,
            file_ref: NodeRef::default(),
            exporting: false,
            import_input: NodeRef::default(),
            importing: None,
            import_reads: 0,
            view,
            _view_handle,
            l10n,
            _l10n_handle,
            showing: None,
        }
    }

    #[inline]
    fn changed(&mut self, ctx: &Context<Self>, old: &Self::Properties) -> bool {
        let Props {
            view,
            ready,
            menus,
            onwebsocketerror: _,
            onsettings: _,
        } = ctx.props();

        *view != old.view || *ready != old.ready || *menus != old.menus
    }

    #[inline]
    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::Redraw => true,
            Msg::SetMixView(view) => {
                let joined = self.view.session() != view.session();
                self.view = view;

                if joined {
                    self.view.ensure(ctx.props().view);
                }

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
                self.view.set_page(ctx.props().view, group, page);
                false
            }
            Msg::AddPort(direction, signal) => {
                self.global.add_port(direction, Kind::Stereo, signal);
                self.add_at = None;
                true
            }
            Msg::AddBus(signal) => {
                self.global.add_bus(Kind::Stereo, signal);
                self.add_at = None;
                true
            }
            Msg::AddMenu(at) => {
                self.add_at = at;
                true
            }
            Msg::ViewMenu(open) => {
                self.view_menu = open;
                true
            }
            Msg::FileMenu(open) => {
                self.file_menu = open;
                true
            }
            Msg::Export(open) => {
                self.exporting = open;
                true
            }
            Msg::ChooseImport => {
                if let Some(input) = self.import_input.cast::<HtmlInputElement>() {
                    input.set_value("");
                    input.click();
                }

                false
            }
            Msg::ImportPicked => {
                let Some(file) = self
                    .import_input
                    .cast::<HtmlInputElement>()
                    .and_then(|input| input.files())
                    .and_then(|files| files.get(0))
                else {
                    return false;
                };

                crate::file_io::read_text(&file, ctx.link().callback(Msg::ImportRead));
                false
            }
            Msg::ImportRead(text) => {
                self.import_reads = self.import_reads.wrapping_add(1);
                self.importing = Some(text.map(AttrValue::from));
                true
            }
            Msg::CloseImport => {
                self.importing = None;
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

                if delta == 0 {
                    return false;
                }

                source.reorder(&self.global, delta);
                false
            }
            Msg::ClearFeeding => {
                self.view.clear_feeding(ctx.props().view);
                false
            }
        }
    }

    /// **Say the page is showing, and go on saying it until this view goes.**
    /// The token is taken once, on the first render that has everything, and
    /// dropped with the component; a view that loses `ready` afterwards is
    /// still on screen and still holds it.
    fn rendered(&mut self, ctx: &Context<Self>, _: bool) {
        if ctx.props().ready && self.showing.is_none() {
            self.showing = Some(crate::e2e::showing("page-mix"));
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let buses = self.global.buses().borrow();
        let config = self.view.config(ctx.props().view);
        let editing = self.view.editing(ctx.props().view);

        let feeding = self.view.feeding(ctx.props().view);

        let view_id = ctx.props().view;

        let tools = vec![
            RelatedItem {
                test: "mix-file",
                icon: "document",
                tooltip: self.l10n.text("mix-file-hint").into(),
                label: Some(self.l10n.text("mix-file").into()),
                opens: true,
                node_ref: self.file_ref.clone(),
                onpress: ctx.link().callback(|_: MouseEvent| Msg::FileMenu(true)),
                ..Default::default()
            },
            RelatedItem {
                test: "mix-view",
                icon: "eye",
                tooltip: self.l10n.text("mix-view-hint").into(),
                label: Some(self.l10n.text("mix-view").into()),
                opens: true,
                node_ref: self.view_ref.clone(),
                onpress: ctx.link().callback(|_: MouseEvent| Msg::ViewMenu(true)),
                ..Default::default()
            },
            RelatedItem {
                test: "mix-edit",
                icon: "pencil-square",
                tooltip: self
                    .l10n
                    .text(if editing {
                        "mix-editing-hint"
                    } else {
                        "mix-edit-hint"
                    })
                    .into(),
                onpress: {
                    let view = self.view.clone();
                    Callback::from(move |_: MouseEvent| view.set_editing(view_id, !editing))
                },
                pressed: Some(editing),
                ..Default::default()
            },
            RelatedItem {
                test: "mix-settings",
                icon: "cog-6-tooth",
                tooltip: self.l10n.text("mix-settings-hint").into(),
                onpress: {
                    let onsettings = ctx.props().onsettings.clone();
                    Callback::from(move |_: MouseEvent| onsettings.emit(()))
                },
                ..Default::default()
            },
        ];

        let direction_strips = |direction: Direction| {
            let shown = match direction {
                Direction::Input => config.show_inputs || feeding.is_some(),
                Direction::Output => config.show_outputs,
            };

            if !shown {
                return None;
            }

            let group = Group::Ports(direction);

            let given_over = feeding.filter(|_| direction == Direction::Input).and_then(
                |feeding| match feeding {
                    Feeding::Dca(dca_id) => {
                        let dcas = self.global.dcas().borrow();
                        let dca = dcas.get(&dca_id)?;

                        let title = self
                            .l10n
                            .msg("mix-group-connect", &args([("dca", dca.name.as_str())]));

                        let strips = self.connect_strips(ctx, dca);
                        let (page, on_page) = self.page_of(ctx, group, &strips);

                        Some(html! {
                            <div class={classes!(stack(Gap::Tight), class::GROUP)} key="connects">
                                <h4 class={class::GROUP_TITLE}>
                                    <icon
                                        name={Group::Dcas.icon()}
                                        class={class::GROUP_TITLE_GLYPH}
                                        aria-hidden="true"
                                    />
                                    <span class={class::GROUP_NAME}>{title}</span>
                                </h4>

                                <div class={classes!(ClusterProps { gap: Gap::Normal, justify: Justify::Start, align: Align::Stretch, nowrap: true, ..Default::default() }.classes(), class::STRIPS)}>
                                    {self.page_column(ctx, group, page, strips.len())}
                                    {for on_page.iter().cloned()}
                                </div>
                            </div>
                        })
                    }
                    Feeding::Routes(key, flow) => {
                        let drawn = self
                            .route_groups(ctx, key, flow)
                            .into_iter()
                            .map(|(group, strips)| {
                                let (page, on_page) = self.page_of(ctx, group, &strips);

                                html! {
                                    <div
                                        class={classes!(stack(Gap::Tight), class::GROUP)}
                                        key={format!("{flow}-{key}-{}", group.to_token())}
                                    >
                                        <h4 class={class::GROUP_TITLE}>
                                            <icon
                                                name={group.icon()}
                                                class={class::GROUP_TITLE_GLYPH}
                                                aria-hidden="true"
                                            />
                                            <span class={class::GROUP_NAME}>
                                                {self.group_name(group)}
                                            </span>
                                        </h4>

                                        <div class={classes!(ClusterProps { gap: Gap::Normal, justify: Justify::Start, align: Align::Stretch, nowrap: true, ..Default::default() }.classes(), class::STRIPS)}>
                                            {self.page_column(ctx, group, page, strips.len())}
                                            {for on_page.iter().cloned()}
                                        </div>
                                    </div>
                                }
                            })
                            .collect::<Vec<_>>();

                        Some(html! { <>{for drawn}</> })
                    }
                },
            );

            if let Some(drawn) = given_over {
                return Some(drawn);
            }

            let ports = self.global.ports().borrow();
            let owned = controllers::owned_ports(&self.global);

            let of_direction = ports
                .values()
                .filter(|p| p.direction == direction && !owned.contains(&p.id))
                .filter(|p| editing || config.shows(StripKey::Port(direction, p.id)))
                .collect::<Vec<_>>();

            if of_direction.is_empty() && !editing {
                return None;
            }

            let (page, on_page) = self.page_of(ctx, group, &of_direction);

            Some(html! {
                <div class={classes!(stack(Gap::Tight), class::GROUP)} key={format!("ports-{direction}")}>
                    <h4 class={class::GROUP_TITLE}>
                        <icon name={group.icon()} aria-hidden="true" />
                        <span class={class::GROUP_NAME}>{self.l10n.text(direction.long())}</span>
                    </h4>

                    <div class={classes!(ClusterProps { gap: Gap::Normal, justify: Justify::Start, align: Align::Stretch, nowrap: true, ..Default::default() }.classes(), class::STRIPS)}>
                        {self.page_column(ctx, group, page, of_direction.len())}

                        {for on_page.iter().map(|p| self.strip(ctx, StripTarget::Port(direction, p.id)))}

                        if editing {
                            {self.add_strip(ctx, Add::Port(direction))}
                        }
                    </div>
                </div>
            })
        };

        let bus_strip = |bus: &&crate::state::Bus| -> Option<Html> {
            let bus_id = bus.id;

            if !config.show_buses {
                return None;
            }

            if !editing && !config.shows(StripKey::Bus(bus_id)) {
                return None;
            }

            Some(self.strip(ctx, StripTarget::Bus(bus_id)))
        };

        let mut inner = VList::default();
        inner.extend(direction_strips(Direction::Input));

        if feeding.is_some() {
            return html! {
                <div class={classes!(stack(Gap::Tight), class::WORKSPACE)}>
                    <RelatedToolbar
                        label={self.l10n.text("window-tools-label")}
                        host={ctx.props().menus.clone()}
                        items={tools}
                    />
                    {self.showing_bar(ctx, &config)}
                    if config.show_config {
                        <ConfigStrip />
                    }
                    <div class={classes!(ClusterProps { gap: Gap::Normal, justify: Justify::Start, align: Align::Stretch, nowrap: true, ..Default::default() }.classes(), class::GROUPS)}>{inner}</div>
                    {self.view_menu(ctx, &config)}
                    {self.file_menu(ctx)}
                    {self.file_dialogs(ctx)}
                </div>
            };
        }

        let all_buses = buses.values().collect::<Vec<_>>();
        let (bus_page, shown_buses) = self.page_of(ctx, Group::Buses, &all_buses);
        let bus_group = shown_buses.iter().filter_map(bus_strip).collect::<Vec<_>>();

        if config.show_buses || !bus_group.is_empty() {
            inner.push(html! {
                <div class={classes!(stack(Gap::Tight), class::GROUP)} key="buses">
                    <h4 class={class::GROUP_TITLE}>
                        <icon name={Group::Buses.icon()} aria-hidden="true" />
                        <span class={class::GROUP_NAME}>{self.l10n.text("mix-group-buses")}</span>
                    </h4>
                    <div class={classes!(ClusterProps { gap: Gap::Normal, justify: Justify::Start, align: Align::Stretch, nowrap: true, ..Default::default() }.classes(), class::STRIPS)}>
                        {self.page_column(ctx, Group::Buses, bus_page, all_buses.len())}
                        {for bus_group}
                        if config.show_buses && editing {
                            {self.add_strip(ctx, Add::Bus)}
                        }
                    </div>
                </div>
            });
        }

        inner.extend(direction_strips(Direction::Output));

        let dcas = self.global.dcas().borrow();
        let all_dcas = dcas
            .values()
            .filter(|d| editing || config.shows(StripKey::Dca(d.id)))
            .collect::<Vec<_>>();

        if config.show_dcas {
            let (dca_page, shown_dcas) = self.page_of(ctx, Group::Dcas, &all_dcas);

            if !shown_dcas.is_empty() || editing {
                inner.push(html! {
                    <div class={classes!(stack(Gap::Tight), class::GROUP)} key="dcas">
                        <h4 class={class::GROUP_TITLE}>
                            <icon name={Group::Dcas.icon()} aria-hidden="true" />
                            <span class={class::GROUP_NAME}>{self.l10n.text("mix-group-dcas")}</span>
                        </h4>
                        <div class={classes!(ClusterProps { gap: Gap::Normal, justify: Justify::Start, align: Align::Stretch, nowrap: true, ..Default::default() }.classes(), class::STRIPS)}>
                            {self.page_column(ctx, Group::Dcas, dca_page, all_dcas.len())}
                            {for shown_dcas.iter().map(|d| self.strip(ctx, StripTarget::Dca(d.id)))}
                            if editing {
                                {self.add_strip(ctx, Add::Dca)}
                            }
                        </div>
                    </div>
                });
            }
        }

        html! {
            <div class={classes!(stack(Gap::Tight), class::WORKSPACE)}>
                <RelatedToolbar
                    label={self.l10n.text("window-tools-label")}
                    host={ctx.props().menus.clone()}
                    items={tools}
                />
                {self.showing_bar(ctx, &config)}
                if config.show_config {
                    <ConfigStrip />
                }

                <div class={classes!(ClusterProps { gap: Gap::Normal, justify: Justify::Start, align: Align::Stretch, nowrap: true, ..Default::default() }.classes(), class::GROUPS)}>
                    {inner}
                </div>

                {self.view_menu(ctx, &config)}
                {self.file_menu(ctx)}
                {self.file_dialogs(ctx)}
                {self.add_menu(ctx)}
            </div>
        }
    }
}

impl Mix {
    /// This mixer written out to a file, or read back from one.
    fn file_menu(&self, ctx: &Context<Self>) -> Html {
        if !self.file_menu {
            return Html::default();
        }

        let link = ctx.link();

        html! {
            <ContextMenu
                icon="document"
                prompt={self.l10n.text("mix-file")}
                anchor={self.file_ref.clone()}
                on_close={link.callback(|()| Msg::FileMenu(false))}
            >
                <menu-group>
                    {MenuRow::new(
                        "mix-export",
                        "arrow-up-tray",
                        self.l10n.text("mix-export-hint"),
                        self.l10n.text("mix-export"),
                        link.batch_callback(|_: MouseEvent| {
                            vec![Msg::FileMenu(false), Msg::Export(true)]
                        }),
                    ).render()}
                    {MenuRow::new(
                        "mix-import",
                        "arrow-down-tray",
                        self.l10n.text("mix-import-hint"),
                        self.l10n.text("mix-import"),
                        link.batch_callback(|_: MouseEvent| {
                            vec![Msg::FileMenu(false), Msg::ChooseImport]
                        }),
                    ).render()}
                </menu-group>
            </ContextMenu>
        }
    }

    /// The desk export, opened with this mixer as the only one chosen, and
    /// the desk import, opened on this mixer, with the file chooser it starts
    /// from.
    fn file_dialogs(&self, ctx: &Context<Self>) -> Html {
        let link = ctx.link();
        let mixer = Some(ctx.props().view);

        let export = self.exporting.then(|| {
            html! {
                <ExportDesk {mixer} on_close={link.callback(|()| Msg::Export(false))} />
            }
        });

        let import = self.importing.as_ref().map(|text| {
            html! {
                <ImportDesk
                    key={self.import_reads}
                    text={text.clone()}
                    {mixer}
                    on_again={link.callback(|()| Msg::ChooseImport)}
                    on_close={link.callback(|()| Msg::CloseImport)}
                />
            }
        });

        html! {
            <>
                {export}
                {import}
                <input
                    ref={self.import_input.clone()}
                    type="file"
                    class={class::OFFSCREEN}
                    accept=".json,application/json"
                    data-test="mix-import-file"
                    onchange={link.callback(|_: Event| Msg::ImportPicked)}
                />
            </>
        }
    }

    /// Which signal the channel about to be made carries, asked only when
    /// somebody asks.
    fn add_menu(&self, ctx: &Context<Self>) -> Html {
        let Some((x, y, what)) = self.add_at else {
            return Html::default();
        };

        let link = ctx.link();

        html! {
            <ContextMenu
                icon="plus"
                test="add-signal"
                prompt={self.l10n.text("mix-add-signal")}
                at={(x, y)}
                on_close={link.callback(|()| Msg::AddMenu(None))}
            >
                <menu-group class={class::SEGMENTED}>
                    <sockel::Button
                        testid="add-signal-audio"
                        onclick={link.callback(move |_: MouseEvent| what.message(Signal::Audio))}
                    >
                        {self.l10n.text("mix-add-signal-audio")}
                    </sockel::Button>

                    <sockel::Button
                        testid="add-signal-midi"
                        onclick={link.callback(move |_: MouseEvent| what.message(Signal::Midi))}
                    >
                        {self.l10n.text("mix-add-signal-midi")}
                    </sockel::Button>
                </menu-group>
            </ContextMenu>
        }
    }

    /// One strip of the mixer.
    fn strip(&self, ctx: &Context<Self>, target: StripTarget) -> Html {
        let key = match target {
            StripTarget::Port(_, id) => format!("port-{id}"),
            StripTarget::Send(bus, port) => format!("bus-input-{bus}-{port}"),
            StripTarget::Bus(id) => format!("bus-{id}"),
            StripTarget::Dca(id) => format!("dca-{id}"),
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
    fn send_strips(&self, ctx: &Context<Self>, bus: &crate::state::Bus) -> Vec<Html> {
        let show_all = self.view.config(ctx.props().view).show_all_routes;
        let ports = self.global.ports().borrow();
        let owned = controllers::owned_ports(&self.global);

        let mut sending = ports
            .values()
            .filter(|p| p.direction == Direction::Input && !owned.contains(&p.id))
            .filter(|p| show_all || bus.inputs.get(&p.id).is_some_and(|input| input.enabled))
            .collect::<Vec<_>>();

        sending.sort_by_key(|p| (p.order, p.id));

        sending
            .into_iter()
            .map(|p| self.strip(ctx, StripTarget::Send(bus.id, p.id)))
            .collect()
    }

    /// What the section is named after, and the picture that stands with it:
    /// the strip whose routes are on show, or `None` where that strip is gone.
    /// What a run of strips is called where it is titled.
    fn group_name(&self, group: Group) -> Html {
        match group {
            Group::Ports(direction) => html! { {self.l10n.text(direction.long())} },
            Group::Buses => html! { {self.l10n.text("mix-group-buses")} },
            Group::Dcas => html! { {self.l10n.text("mix-group-dcas")} },
        }
    }

    fn route_head(&self, key: StripKey) -> Option<(String, &'static str, Style)> {
        Some(match key {
            StripKey::Port(direction, id) => {
                let ports = self.global.ports().borrow();
                let port = ports.get(&id)?;
                (
                    port.name.clone(),
                    Group::Ports(direction).icon(),
                    port.style,
                )
            }
            StripKey::Bus(id) => {
                let buses = self.global.buses().borrow();
                let bus = buses.get(&id)?;
                (bus.name.clone(), Group::Buses.icon(), bus.style)
            }
            StripKey::Dca(_) => return None,
        })
    }

    /// What this mixer's inputs section has been given over to, said once at
    /// the top of it: a control that shows every strip on the far side rather
    /// than only the ones with a live route, where that distinction means
    /// anything, and a control that gives the section back. `None` where
    /// `feeding` no longer names anything real.
    fn showing_row(
        &self,
        ctx: &Context<Self>,
        config: &MixConfig,
        feeding: Feeding,
    ) -> Option<Html> {
        let said = match feeding {
            Feeding::Dca(dca_id) => {
                let dcas = self.global.dcas().borrow();

                dcas.get(&dca_id)
                    .map(|dca| ("mix-showing-connects", dca.name.clone(), dca.style))
            }
            Feeding::Routes(key, flow) => self.route_head(key).map(|(name, _, style)| {
                let label = match flow {
                    Flow::Receives => "mix-showing-feeds",
                    Flow::Sends => "mix-showing-sends",
                };

                (label, name, style)
            }),
        };

        let (label, name, style) = said?;

        let show_all_toggle = matches!(feeding, Feeding::Routes(..)).then(|| {
            let show_all = config.show_all_routes;
            let next = config.with_show_all_routes(!show_all);
            let onclick = ctx
                .link()
                .callback(move |_: MouseEvent| Msg::SetConfig(next.clone()));

            html! {
                <Toggle
                    class={class::PACKED}
                    active={show_all}
                    pressed={show_all}
                    test="mix-showing-all"
                    title={self.l10n.text("mix-showing-all-hint")}
                    {onclick}
                >
                    <icon name="eye" class={class::TOGGLE_GLYPH} aria-hidden="true" />
                    <span>{self.l10n.text("mix-showing-all-name")}</span>
                </Toggle>
            }
        });

        let onclear = ctx.link().callback(|()| Msg::ClearFeeding);

        Some(html! {
            <FilterBar
                label={self.l10n.text(label)}
                test="mix-showing-bar"
                label_test="mix-showing-text"
                clear_test="mix-showing-clear"
                actions={show_all_toggle}
                {onclear}
            >
                {chip(name, style, "mix-showing-chip")}
            </FilterBar>
        })
    }

    /// The strip a route section is *about*, drawn at the head of its own run.
    fn subject_strip(&self, ctx: &Context<Self>, key: StripKey) -> Option<Html> {
        Some(match key {
            StripKey::Port(direction, id) => self.strip(ctx, StripTarget::Port(direction, id)),
            StripKey::Bus(id) => self.strip(ctx, StripTarget::Bus(id)),
            StripKey::Dca(_) => return None,
        })
    }

    /// The strips on the other end of one strip's routes, grouped by kind. The
    /// subject stands at the edge the signal reads towards, in the run beside it
    /// rather than a group of its own.
    fn route_groups(
        &self,
        ctx: &Context<Self>,
        key: StripKey,
        flow: Flow,
    ) -> Vec<(Group, Vec<Html>)> {
        let mut groups = self.route_far_groups(ctx, key, flow);
        groups.retain(|(_, strips)| !strips.is_empty());

        let Some(subject) = self.subject_strip(ctx, key) else {
            return groups;
        };

        let beside = match flow {
            Flow::Sends => groups.first_mut(),
            Flow::Receives => groups.last_mut(),
        };

        match beside {
            Some((_, strips)) => match flow {
                Flow::Sends => strips.insert(0, subject),
                Flow::Receives => strips.push(subject),
            },
            None => groups.push((key.group(), vec![subject])),
        }

        groups
    }

    /// The far end of each of one strip's routes, which is the run itself, in
    /// the order a mixer draws those runs: buses before ports.
    fn route_far_groups(
        &self,
        ctx: &Context<Self>,
        key: StripKey,
        flow: Flow,
    ) -> Vec<(Group, Vec<Html>)> {
        match (key, flow) {
            (StripKey::Bus(bus_id), Flow::Receives) => {
                let buses = self.global.buses().borrow();

                let Some(bus) = buses.get(&bus_id) else {
                    return Vec::new();
                };

                vec![(Group::Ports(Direction::Input), self.send_strips(ctx, bus))]
            }
            (StripKey::Bus(bus_id), Flow::Sends) => {
                let buses = self.global.buses().borrow();

                let Some(bus) = buses.get(&bus_id) else {
                    return Vec::new();
                };

                let strips = self
                    .port_strips(ctx, Direction::Output, |to| {
                        !bus.output_delivery(to)
                            .is_empty(bus.kind.channels().max(1), to.kind.channels().max(1))
                    })
                    .into_iter()
                    .map(|id| self.strip(ctx, StripTarget::BusOut(bus_id, id, flow)))
                    .collect();

                vec![(Group::Ports(Direction::Output), strips)]
            }
            (StripKey::Port(Direction::Input, from_id), Flow::Sends) => {
                let show_all = self.view.config(ctx.props().view).show_all_routes;
                let buses = self.global.buses().borrow();
                let ports = self.global.ports().borrow();

                let Some(from) = ports.get(&from_id) else {
                    return Vec::new();
                };

                let mut into = buses
                    .values()
                    .filter(|b| {
                        show_all
                            || !b
                                .input_delivery(from)
                                .is_empty(from.kind.channels().max(1), b.kind.channels().max(1))
                    })
                    .map(|b| (b.order, b.id))
                    .collect::<Vec<_>>();

                into.sort();

                let sends = into
                    .into_iter()
                    .map(|(_, bus_id)| self.strip(ctx, StripTarget::Send(bus_id, from_id)))
                    .collect();

                let direct = self
                    .port_strips(ctx, Direction::Output, |to| {
                        !from
                            .direct_delivery(to)
                            .is_empty(from.kind.channels().max(1), to.kind.channels().max(1))
                    })
                    .into_iter()
                    .map(|to_id| self.strip(ctx, StripTarget::Direct(from_id, to_id, flow)))
                    .collect();

                vec![
                    (Group::Buses, sends),
                    (Group::Ports(Direction::Output), direct),
                ]
            }
            (StripKey::Port(Direction::Output, to_id), Flow::Receives) => {
                let show_all = self.view.config(ctx.props().view).show_all_routes;
                let buses = self.global.buses().borrow();
                let ports = self.global.ports().borrow();

                let Some(to) = ports.get(&to_id) else {
                    return Vec::new();
                };

                let mut from_buses = buses
                    .values()
                    .filter(|b| {
                        show_all
                            || !b
                                .output_delivery(to)
                                .is_empty(b.kind.channels().max(1), to.kind.channels().max(1))
                    })
                    .map(|b| (b.order, b.id))
                    .collect::<Vec<_>>();

                from_buses.sort();

                let sends = from_buses
                    .into_iter()
                    .map(|(_, bus_id)| self.strip(ctx, StripTarget::BusOut(bus_id, to_id, flow)))
                    .collect();

                let direct = self
                    .port_strips(ctx, Direction::Input, |from| {
                        !from
                            .direct_delivery(to)
                            .is_empty(from.kind.channels().max(1), to.kind.channels().max(1))
                    })
                    .into_iter()
                    .map(|from_id| self.strip(ctx, StripTarget::Direct(from_id, to_id, flow)))
                    .collect();

                vec![
                    (Group::Buses, sends),
                    (Group::Ports(Direction::Input), direct),
                ]
            }
            _ => Vec::new(),
        }
    }

    /// The ports of one side, in mixer order, filtered to those that are
    /// wired unless the routes filter is showing everything.
    fn port_strips(
        &self,
        ctx: &Context<Self>,
        direction: Direction,
        wired: impl Fn(&Port) -> bool,
    ) -> Vec<PortId> {
        let show_all = self.view.config(ctx.props().view).show_all_routes;
        let ports = self.global.ports().borrow();
        let owned = controllers::owned_ports(&self.global);

        let mut of_direction = ports
            .values()
            .filter(|p| p.direction == direction && !owned.contains(&p.id))
            .filter(|p| show_all || wired(p))
            .map(|p| (p.order, p.id))
            .collect::<Vec<_>>();

        of_direction.sort();
        of_direction.into_iter().map(|(_, id)| id).collect()
    }

    /// The DCA's own strip, pinned to the left as a bus's or a port's own is,
    /// followed by the strips it connects to.
    fn connect_strips(&self, ctx: &Context<Self>, dca: &crate::state::Dca) -> Vec<Html> {
        let editing = self.view.editing(ctx.props().view);
        let ports = self.global.ports().borrow();
        let owned = controllers::owned_ports(&self.global);

        let mut connected = ports
            .values()
            .filter(|p| !owned.contains(&p.id))
            .filter(|p| editing || dca.targets.contains(&api::DcaTarget::Port { id: p.id }))
            .map(|p| (p.direction, p.order, p.id))
            .collect::<Vec<_>>();

        connected.sort();

        let buses = self.global.buses().borrow();

        let mut linked_buses = buses
            .values()
            .filter(|b| editing || dca.targets.contains(&api::DcaTarget::Bus { id: b.id }))
            .map(|b| (b.order, b.id))
            .collect::<Vec<_>>();

        linked_buses.sort();

        let mut out = vec![self.strip(ctx, StripTarget::Dca(dca.id))];

        out.extend(
            connected
                .into_iter()
                .map(|(direction, _, id)| self.strip(ctx, StripTarget::Port(direction, id))),
        );

        out.extend(
            linked_buses
                .into_iter()
                .map(|(_, id)| self.strip(ctx, StripTarget::Bus(id))),
        );

        out
    }

    /// **What the mixer's inputs section has been given over to, if anything.**
    /// The one row left standing in the content: while a mixer shows another
    /// strip's routes it is the only way back, so it cannot live behind a
    /// press the way the rest of what this view shows now does.
    fn showing_bar(&self, ctx: &Context<Self>, config: &MixConfig) -> Html {
        let feeding = self.view.feeding(ctx.props().view);

        let Some(showing_row) = feeding.and_then(|feeding| self.showing_row(ctx, config, feeding))
        else {
            return html!();
        };

        html! {
            <div class={sockel::PanelProps { ground: PanelGround::Sunk, ..Default::default() }.classes()} data-test="mix-bar">
                {showing_row}
            </div>
        }
    }

    /// **What this view shows: which groups, and how many strips of each at a
    /// time.** Behind the View button on the mixer's own toolbar, rather than
    /// on a band above the strips.
    ///
    /// These are switches for the whole window, and a window's switches belong
    /// where the window's other menus are. On a band they cost every strip in
    /// the mixer the height they stood in - which is the height a fader is read
    /// by, and the reason somebody had asked for a control that hid the band
    /// again. A menu is that control, and a better one: nothing to hide and
    /// nothing to put back.
    ///
    /// The mixer's name and colour are still not here. They are settings rather
    /// than what the view is narrowed to, and the cog opens the window holding
    /// them.
    fn view_menu(&self, ctx: &Context<Self>, config: &MixConfig) -> Html {
        if !self.view_menu {
            return Html::default();
        }

        let link = ctx.link();

        let group = |label: &'static str, test: &'static str, shown: bool, next: MixConfig| {
            let onclick = link.callback(move |_: MouseEvent| Msg::SetConfig(next.clone()));

            html! {
                <sockel::MenuItem
                    testid={test}
                    class={classes!(shown.then_some(class::ACTIVE))}
                    pressed={shown}
                    {onclick}
                    icon={html! { <icon name={if shown { "eye" } else { "eye-slash" }} /> }}
                >
                    {self.l10n.text(label)}
                </sockel::MenuItem>
            }
        };

        let sizes = PAGE_SIZES
            .iter()
            .map(|&size| {
                let label = if size == PAGE_ALL {
                    self.l10n.text("mix-page-all").into()
                } else {
                    AttrValue::from(size.to_string())
                };

                let key = if size == PAGE_ALL {
                    "all".to_owned()
                } else {
                    size.to_string()
                };

                Choice::new(size, label).key(key)
            })
            .collect::<Vec<_>>();

        let on_size = {
            let config = config.clone();
            link.callback(move |size: usize| Msg::SetConfig(config.with_page_size(size)))
        };

        html! {
            <ContextMenu
                icon="eye"
                prompt={self.l10n.text("mix-view")}
                anchor={self.view_ref.clone()}
                on_close={link.callback(|()| Msg::ViewMenu(false))}
            >
                <menu-label>{self.l10n.text("mix-view-groups")}</menu-label>
                {group("mix-group-inputs", "mix-group-inputs", config.show_inputs, MixConfig {
                    show_inputs: !config.show_inputs,
                    ..config.clone()
                })}
                {group("mix-group-buses", "mix-group-buses", config.show_buses, MixConfig {
                    show_buses: !config.show_buses,
                    ..config.clone()
                })}
                {group("mix-group-outputs", "mix-group-outputs", config.show_outputs, MixConfig {
                    show_outputs: !config.show_outputs,
                    ..config.clone()
                })}
                {group("mix-group-dcas", "mix-group-dcas", config.show_dcas, MixConfig {
                    show_dcas: !config.show_dcas,
                    ..config.clone()
                })}
                {group("mix-group-config", "mix-group-config", config.show_config, MixConfig {
                    show_config: !config.show_config,
                    ..config.clone()
                })}

                <menu-label>{self.l10n.text("mix-page-size")}</menu-label>
                <menu-item class={class::MENU_FORM}>
                    <ChoiceBar<usize>
                        current={config.page_size}
                        options={sizes}
                        prompt={self.l10n.text("mix-page-size")}
                        stretch=true
                        class={classes!(class::CHOICE_TRACK, class::MIX_PAGE_SIZES)}
                        onchange={on_size}
                        test="mix-page-size"
                    />
                </menu-item>
            </ContextMenu>
        }
    }

    /// How far `source` has to move to land in the last place on `page`.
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
    fn add_strip(&self, ctx: &Context<Self>, what: Add) -> Html {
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
            Add::Port(Direction::Input) => self.l10n.text("mix-add-port-hint-input"),
            Add::Port(Direction::Output) => self.l10n.text("mix-add-port-hint-output"),
            Add::Bus => self.l10n.text("mix-add-bus-hint"),
            Add::Dca => self.l10n.text("mix-add-dca-hint"),
        };

        html! {
            <add-strip data-test={match what {
                Add::Port(Direction::Input) => "add-input",
                Add::Port(Direction::Output) => "add-output",
                Add::Bus => "add-bus",
                Add::Dca => "add-dca",
            }} {title} {onclick} {oncontextmenu}>
                <icon name="plus" />
                <span>{self.l10n.text("mix-add")}</span>
            </add-strip>
        }
    }

    /// The page of a group that is on screen, and the strips it holds.
    fn page_of<'a, T>(&self, ctx: &Context<Self>, group: Group, all: &'a [T]) -> (usize, &'a [T]) {
        let config = self.view.config(ctx.props().view);
        let page = config.page(group).min(config.pages(all.len()) - 1);

        let (start, end) = config.page_range(page, all.len());
        (page, &all[start..end])
    }

    /// The pages of a group, standing where its first strip would, or nothing
    /// at all when the group fits on one page.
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

            title.push_str(&self.l10n.text("mix-page-drop"));

            let ondragover = link.callback(move |event: DragEvent| {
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
                        active.then_some(class::ACTIVE),
                        (self.view.landing() == Some(Landing::Page(group, to))).then_some(class::TARGET),
                    )}
                    aria-current={active.then_some("true")}
                    role="button"
                    tabindex="0"
                    {title}
                    {onclick}
                    onkeydown={press()}
                    {ondragover}
                    {ondragleave}
                    {ondrop}
                >
                    {label}
                </page>
            })
        };

        html! { <div class={classes!(stack(Gap::Tight), class::PAGES)}>{for (0..pages).filter_map(button)}</div> }
    }
}
