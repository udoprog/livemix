//! DCAs: which fader this strip is connected to, and which strips a fader connects to.

use api::{DcaId, DcaTarget};
use sockel::{Align, ClusterProps, Gap, Justify, stack};
use yew::prelude::*;

use crate::class;
use crate::components::EntityTable;
use crate::ctx::{link_ctx, use_ctx};
use crate::l10n::{Phrases, args};
use crate::state::Global;
use crate::state::{Change, Dca, Listener, use_changes};
use crate::ui::{ContextMenu, MenuItem};

pub(crate) enum Msg {
    Changed,
    SetL10n(Phrases),
    Assign(DcaId, bool),
    AddMenu(Option<(f64, f64)>),
}

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    pub(crate) target: DcaTarget,
}

/// The DCAs this strip is under, one row each, with the press that takes it
/// back out. Putting it under another one is the ghost at the foot, which opens
/// what is left to choose from.
pub(crate) struct Dcas {
    global: Global,
    _global_handle: Option<ContextHandle<Global>>,
    _dcas: Listener<Change<DcaId>>,
    l10n: Phrases,
    _l10n_handle: Option<ContextHandle<Phrases>>,
    add_at: Option<(f64, f64)>,
}

impl Component for Dcas {
    type Message = Msg;
    type Properties = Props;

    #[inline]
    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = link_ctx::<Self, Global>(ctx.link(), Callback::noop());

        let _dcas = global.on_dcas(ctx.link().callback(|_| Msg::Changed));

        let (l10n, _l10n_handle) =
            link_ctx::<Self, Phrases>(ctx.link(), ctx.link().callback(Msg::SetL10n));

        Self {
            global,
            _global_handle,
            _dcas,
            l10n,
            _l10n_handle,
            add_at: None,
        }
    }

    #[inline]
    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::Changed => true,
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
            Msg::Assign(dca_id, assigned) => {
                self.global.assign_dca(dca_id, ctx.props().target, assigned);
                self.add_at = None;
                true
            }
            Msg::AddMenu(at) => {
                self.add_at = at;
                true
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let link = ctx.link();
        let target = ctx.props().target;
        let dcas = self.global.dcas().borrow();

        let mut rows = Vec::new();
        let mut free = Vec::new();

        for dca in dcas.values() {
            if dca.targets.contains(&target) {
                rows.push(self.row(ctx, dca));
            } else {
                free.push(self.offer(ctx, dca));
            }
        }

        let known = dcas.values().next().is_some();

        let (empty, empty_test) = match (rows.is_empty(), known) {
            (false, _) => (None, None),
            (true, true) => (
                Some(self.l10n.text("dca-unassigned")),
                Some(AttrValue::from("dca-unassigned")),
            ),
            (true, false) => (
                Some(self.l10n.text("dca-none")),
                Some(AttrValue::from("dca-none")),
            ),
        };

        let onadd = (!free.is_empty()).then(|| {
            link.callback(|e: MouseEvent| {
                Msg::AddMenu(Some((f64::from(e.client_x()), f64::from(e.client_y()))))
            })
        });

        html! {
            <>
                <EntityTable
                    test="dca-table"
                    class={class::JOINED_LIST}
                    {empty}
                    {empty_test}
                    {onadd}
                    add_test="dca-add"
                    add_title={self.l10n.text("dca-assign-hint")}
                    add_label={self.l10n.text("dca-assign")}
                >
                    {for rows}
                </EntityTable>

                if let Some((x, y)) = self.add_at {
                    <ContextMenu
                        icon="plus"
                        prompt={self.l10n.text("dca-assign")}
                        at={(x, y)}
                        on_close={link.callback(|()| Msg::AddMenu(None))}
                    >
                        {for free}
                    </ContextMenu>
                }
            </>
        }
    }
}

impl Dcas {
    /// One DCA this strip already rides.
    fn row(&self, ctx: &Context<Self>, dca: &Dca) -> Html {
        let dca_id = dca.id;
        let name = dca.name.clone();

        let onclick = ctx
            .link()
            .callback(move |_: MouseEvent| Msg::Assign(dca_id, false));

        html! {
            <div class={classes!(class::ENTITY_ROW, class::JOINED_ROW)} data-test="dca-assigned" key={dca_id.to_string()}>
                <div class={classes!(ClusterProps { gap: Gap::Normal, justify: Justify::Start, align: Align::Center, nowrap: true, ..Default::default() }.classes(), class::JOINED_CELL, class::COLOURED, class::DCA_CELL)} style={dca.style.port_style()}>
                    <span class={class::DCA_CELL_NAME}>{name.clone()}</span>
                </div>

                <sockel::Button
                    class={classes!(class::JOINED_PRESS, class::JOINED_PRESS_DANGER)}
                    icon={html! { <icon name="x-mark" class={class::DANGER} /> }}
                    testid="dca-unlink"
                    title={self.l10n.msg("dca-unassign", &args([("name", name.as_str())]))}
                    {onclick}
                />
            </div>
        }
    }

    /// One DCA this strip could still be put under.
    fn offer(&self, ctx: &Context<Self>, dca: &Dca) -> Html {
        let dca_id = dca.id;

        let onclick = ctx
            .link()
            .callback(move |_: MouseEvent| Msg::Assign(dca_id, true));

        html! {
            <sockel::MenuItem testid="dca-item" icon={html! { <icon name="plus" /> }} {onclick}>
                <span class={classes!(class::MEMBER_TOKEN, class::DCA_TOKEN)} style={dca.style.port_style()}>{dca.name.clone()}</span>
            </sockel::MenuItem>
        }
    }
}

/// The strip a [`DcaTarget`] names, as a DCA's own edit page lists it.
#[derive(Properties, PartialEq)]
pub(crate) struct ConnectProps {
    pub(crate) dca_id: DcaId,
}

#[function_component]
pub(crate) fn DcaConnect(props: &ConnectProps) -> Html {
    let global = use_ctx::<Global>();

    use_changes(|on| global.on_dcas(on));
    use_changes(|on| global.on_ports(on));
    use_changes(|on| global.on_buses(on));
    let l10n = use_ctx::<Phrases>();

    let dcas = global.dcas();
    let dcas = dcas.borrow();

    let Some(dca) = dcas.get(&props.dca_id) else {
        return html! {};
    };

    if dca.targets.is_empty() {
        return html! {
            <p class={class::FORM_HINT} data-test="dca-connect-none">
                {l10n.text("dca-connect-none")}
            </p>
        };
    }

    let ports = global.ports().borrow();
    let buses = global.buses().borrow();
    let dca_id = props.dca_id;

    let rows = dca.targets.iter().map(|&target| {
        let (name, class) = match target {
            DcaTarget::Port { id } => (
                ports.get(&id).map(|p| p.name.clone()).unwrap_or_default(),
                class::PORT_TOKEN,
            ),
            DcaTarget::Bus { id } => (
                buses.get(&id).map(|b| b.name.clone()).unwrap_or_default(),
                class::BUS_TOKEN,
            ),
        };

        let onclick = {
            let global = global.clone();
            Callback::from(move |_: MouseEvent| global.assign_dca(dca_id, target, false))
        };

        html! {
            <MenuItem
                class={class::ASSIGN_ROW}
                test="dca-connect-item"
                title={l10n.msg("dca-unassign", &args([("name", name.as_str())]))}
                {onclick}
            >
                <div class={classes!(ClusterProps { gap: Gap::Snug, justify: Justify::Start, align: Align::Center, ..Default::default() }.classes(), class::FILL)}>
                    <span class={classes!(class::MEMBER_TOKEN, class)}>{name}</span>
                </div>
                <icon class={class::MENU_GLYPH} name="x-mark" />
            </MenuItem>
        }
    });

    html! {
        <div class={stack(Gap::Tight)} data-test="dca-connect">
            <div class={classes!(stack(Gap::Snug), class::ASSIGN_ROWS)}>
                { for rows }
            </div>
        </div>
    }
}
