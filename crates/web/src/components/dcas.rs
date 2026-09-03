//! DCAs: which fader this strip is connected to, and which strips a fader connects to.

use api::{DcaId, DcaTarget};
use yew::prelude::*;

use crate::ctx::{link_ctx, use_ctx};
use crate::l10n::{L10n, args};
use crate::state::Global;
use crate::state::{Change, Listener, use_changes};
use crate::ui::{press, said};

pub(crate) enum Msg {
    Changed,
    SetL10n(L10n),
    Assign(DcaId, bool),
}

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    pub(crate) target: DcaTarget,
}

/// The assignment editor: every DCA there is, and which of them ride this strip.
pub(crate) struct Dcas {
    global: Global,
    _global_handle: Option<ContextHandle<Global>>,
    _dcas: Listener<Change<DcaId>>,
    l10n: L10n,
    _l10n_handle: Option<ContextHandle<L10n>>,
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
                false
            }
        }
    }

    #[inline]
    fn view(&self, ctx: &Context<Self>) -> Html {
        let target = ctx.props().target;
        let dcas = self.global.dcas().borrow();

        if dcas.values().next().is_none() {
            return html! {
                <p class="form-hint" data-test="dca-none">
                    {self.l10n.text("dca-none")}
                </p>
            };
        }

        let rows = dcas.values().map(|dca| {
            let dca_id = dca.id;
            let is_assigned = dca.targets.contains(&target);

            let onclick = ctx
                .link()
                .callback(move |_: MouseEvent| Msg::Assign(dca_id, !is_assigned));

            html! {
                <section
                    class={classes!("assign-row", "clickable", is_assigned.then_some("active"))}
                    data-test="dca-item"
                    style={dca.style.port_style()}
                    tabindex="0"
                    aria-pressed={said(is_assigned)}
                    {onclick}
                    onkeydown={press()}
                >
                    <span class="member-tokens">
                        <span class="member-token dca-token">{dca.name.clone()}</span>
                    </span>

                    if is_assigned {
                        <icon name="link" />
                    }
                </section>
            }
        });

        html! {
            <dca-assign class="assign-list" data-test="dca-menu">
                <div class="assign-rows">
                    { for rows }
                </div>
            </dca-assign>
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
            <section
                class="assign-row clickable"
                data-test="dca-connect-item"
                title={l10n.msg("dca-unassign", &args([("name", name.as_str())]))}
                tabindex="0"
                {onclick}
                onkeydown={press()}
            >
                <span class="member-tokens">
                    <span class={classes!("member-token", class)}>{name}</span>
                </span>
                <icon name="x-mark" />
            </section>
        }
    });

    html! {
        <dca-assign class="assign-list" data-test="dca-connect">
            <div class="assign-rows">
                { for rows }
            </div>
        </dca-assign>
    }
}
