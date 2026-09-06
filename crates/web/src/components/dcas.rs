//! DCAs: which fader this strip is connected to, and which strips a fader connects to.

use api::{DcaId, DcaTarget};
use yew::prelude::*;

use crate::components::EntityTable;
use crate::ctx::{link_ctx, use_ctx};
use crate::l10n::{L10n, args};
use crate::state::Global;
use crate::state::{Change, Dca, Listener, use_changes};
use crate::ui::{ContextMenu, MenuItem};

/// The columns an assignment row is laid on: the DCA's name, and the press that
/// takes this strip back out from under it.
const COLUMNS: &str = "minmax(0, 1fr) auto";

pub(crate) enum Msg {
    Changed,
    SetL10n(L10n),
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
    l10n: L10n,
    _l10n_handle: Option<ContextHandle<L10n>>,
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
            link_ctx::<Self, L10n>(ctx.link(), ctx.link().callback(Msg::SetL10n));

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
                    class="dca-assignments"
                    columns={COLUMNS}
                    {empty}
                    {empty_test}
                    {onadd}
                    add_test="dca-add"
                    add_title={self.l10n.text("dca-assign-hint")}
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
                        <menu-group>
                            {for free}
                        </menu-group>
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
            <div class="entity-row" data-test="dca-assigned" key={dca_id.to_string()}>
                <span class="entity-name">
                    <span class="member-token dca-token" style={dca.style.port_style()}>{name.clone()}</span>
                </span>

                <span class="actions entity-actions">
                    <button
                        type="button"
                        class="entity-action"
                        data-test="dca-unlink"
                        title={self.l10n.msg("dca-unassign", &args([("name", name.as_str())]))}
                        {onclick}
                    >
                        <icon name="x-mark" />
                    </button>
                </span>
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
            <MenuItem test="dca-item" {onclick}>
                <icon name="plus" class="menu-glyph" aria-hidden="true" />
                <span class="member-token dca-token" style={dca.style.port_style()}>{dca.name.clone()}</span>
            </MenuItem>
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
    let l10n = use_ctx::<L10n>();

    let dcas = global.dcas();
    let dcas = dcas.borrow();

    let Some(dca) = dcas.get(&props.dca_id) else {
        return html! {};
    };

    if dca.targets.is_empty() {
        return html! {
            <p class="form-hint" data-test="dca-connect-none">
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
                "port-token",
            ),
            DcaTarget::Bus { id } => (
                buses.get(&id).map(|b| b.name.clone()).unwrap_or_default(),
                "bus-token",
            ),
        };

        let onclick = {
            let global = global.clone();
            Callback::from(move |_: MouseEvent| global.assign_dca(dca_id, target, false))
        };

        html! {
            <MenuItem
                class="assign-row"
                test="dca-connect-item"
                title={l10n.msg("dca-unassign", &args([("name", name.as_str())]))}
                {onclick}
            >
                <span class="member-tokens">
                    <span class={classes!("member-token", class)}>{name}</span>
                </span>
                <icon name="x-mark" />
            </MenuItem>
        }
    });

    html! {
        <column class="assign-list" data-test="dca-connect">
            <div class="assign-rows">
                { for rows }
            </div>
        </column>
    }
}
