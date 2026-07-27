//! DCAs: which fader is riding this strip, and which strips a fader is riding.
//!
//! Split the same two ways [`crate::components::control_groups`] is, and for the
//! same reason. [`Dcas`] is where the assignment is *made*, in the strip's edit
//! window alongside everything else that is set once and then left alone, and
//! [`DcaRides`] is the same membership read from the DCA's own end. Both are
//! settings, so neither is on the strip: the surface is faders, and a question
//! only asked while the wiring is being changed does not belong on it.
//!
//! The difference from a control group is what the assignment *does*. A control
//! group moves every fader in it to the same place; a DCA leaves every fader
//! where it is and scales what passes it. So a strip can be in both, and the two
//! lists sit beside each other saying different things.

use api::{DcaId, DcaTarget};
use yew::prelude::*;

use crate::l10n::{L10n, args};
use crate::state::Global;
use crate::state::{Change, Listener, use_changes};

pub(crate) enum Msg {
    /// Something this component reads moved.
    Changed,
    SetL10n(L10n),
    /// Put this strip under a DCA, or take it back out.
    Assign(DcaId, bool),
}

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    /// The strip whose membership is being edited.
    pub(crate) target: DcaTarget,
}

/// The assignment editor: every DCA there is, and which of them ride this strip.
///
/// No button to make one here, unlike a control group: a DCA is a strip, and a
/// strip is made on the surface with the other strips, from the slot at the end
/// of its run.
pub(crate) struct Dcas {
    global: Global,
    _global_handle: ContextHandle<Global>,
    /// What this component watches. Held because dropping a listener is how you
    /// stop watching.
    _dcas: Listener<Change<DcaId>>,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
}

impl Component for Dcas {
    type Message = Msg;
    type Properties = Props;

    #[inline]
    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = ctx
            .link()
            .context::<Global>(Callback::noop())
            .expect("missing global");

        let _dcas = global.on_dcas(ctx.link().callback(|_| Msg::Changed));

        let (l10n, _l10n_handle) = ctx
            .link()
            .context::<L10n>(ctx.link().callback(Msg::SetL10n))
            .expect("missing l10n");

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
                // The model has already been told; the redraw follows from its
                // own notification, like every other mutator here.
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
                    class={classes!("group", "clickable", is_assigned.then_some("active"))}
                    data-test="dca-item"
                    style={dca.style.port_style()}
                    {onclick}
                >
                    <span class="member-tokens">
                        <span class="member-token dca-token">{dca.name.clone()}</span>
                    </span>
                    if is_assigned {
                        <span class="icon check" />
                    }
                </section>
            }
        });

        html! {
            <control-group class="control-group-edit" data-test="dca-menu">
                <div class="control-group-list">
                    { for rows }
                </div>
            </control-group>
        }
    }
}

/// The strip a [`DcaTarget`] names, as a DCA's own edit page lists it.
///
/// A DCA has no strips of its own to point at, so its page is the one place the
/// membership is read from the other end: what this fader is riding, by name.
#[derive(Properties, PartialEq)]
pub(crate) struct RidesProps {
    pub(crate) dca_id: DcaId,
}

#[function_component]
pub(crate) fn DcaRides(props: &RidesProps) -> Html {
    let global = use_context::<Global>().expect("missing global");

    // The membership, and the strips whose names are read out of it.
    use_changes(|on| global.on_dcas(on));
    use_changes(|on| global.on_ports(on));
    use_changes(|on| global.on_buses(on));
    let l10n = use_context::<L10n>().expect("missing l10n");

    let dcas = global.dcas();
    let dcas = dcas.borrow();

    let Some(dca) = dcas.get(&props.dca_id) else {
        return html! {};
    };

    if dca.targets.is_empty() {
        return html! {
            <p class="form-hint" data-test="dca-rides-none">
                {l10n.text("dca-rides-none")}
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
                class="group clickable"
                data-test="dca-ride"
                title={l10n.msg("dca-unassign", &args([("name", name.as_str())]))}
                {onclick}
            >
                <span class="member-tokens">
                    <span class={classes!("member-token", class)}>{name}</span>
                </span>
                <span class="icon x-mark" />
            </section>
        }
    });

    html! {
        <control-group class="control-group-edit" data-test="dca-rides">
            <div class="control-group-list">
                { for rows }
            </div>
        </control-group>
    }
}
