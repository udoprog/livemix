//! The warning that something is soloed, and the one press that ends it.

use api::{BusId, DcaId, PortId};

use yew::prelude::*;

use crate::Global;
use crate::class;
use crate::ctx::link_ctx;
use crate::l10n::Phrases;
use crate::state::{Change, Listener};

pub(crate) enum Msg {
    SetL10n(Phrases),
    Changed,
    Clear,
}

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    pub(crate) ready: bool,
}

pub(crate) struct ClearSolo {
    global: Global,
    _global_handle: Option<ContextHandle<Global>>,
    l10n: Phrases,
    _l10n_handle: Option<ContextHandle<Phrases>>,
    _ports: Listener<Change<PortId>>,
    _buses: Listener<Change<BusId>>,
    _dcas: Listener<Change<DcaId>>,
    soloed: bool,
}

impl Component for ClearSolo {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = link_ctx::<Self, Global>(ctx.link(), Callback::noop());

        let (l10n, _l10n_handle) =
            link_ctx::<Self, Phrases>(ctx.link(), ctx.link().callback(Msg::SetL10n));

        let _ports = global.on_ports(ctx.link().callback(|_| Msg::Changed));
        let _buses = global.on_buses(ctx.link().callback(|_| Msg::Changed));
        let _dcas = global.on_dcas(ctx.link().callback(|_| Msg::Changed));

        let soloed = global.soloed();

        Self {
            global,
            _global_handle,
            l10n,
            _l10n_handle,
            _ports,
            _buses,
            _dcas,
            soloed,
        }
    }

    fn update(&mut self, _: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
            Msg::Changed => {
                let soloed = self.global.soloed();

                if self.soloed == soloed {
                    return false;
                }

                self.soloed = soloed;
                true
            }
            Msg::Clear => {
                self.global.clear_solos();

                self.soloed = self.global.soloed();
                true
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        if !self.soloed {
            return Html::default();
        }

        html! {
            <button
                type="button"
                class={class::TOOLBAR_SOLO}
                data-test="clear-solo"
                disabled={!ctx.props().ready}
                title={self.l10n.text("toolbar-clear-solo-hint")}
                onclick={ctx.link().callback(|_: MouseEvent| Msg::Clear)}
            >
                {self.l10n.text("toolbar-clear-solo")}
            </button>
        }
    }
}
