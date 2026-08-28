//! The warning that something is soloed, and the one press that ends it.

use api::{BusId, DcaId, PortId};
use wasm_bindgen::UnwrapThrowExt;
use yew::prelude::*;

use crate::Global;
use crate::l10n::L10n;
use crate::state::{Change, Listener};

pub(crate) enum Msg {
    SetL10n(L10n),
    Changed,
    Clear,
}

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    pub(crate) ready: bool,
}

pub(crate) struct ClearSolo {
    global: Global,
    _global_handle: ContextHandle<Global>,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
    // **Subscribed rather than handed down.** This reads the model instead of
    // its props, and Yew skips `changed` entirely when properties compare
    // equal, so a component that is not told cannot be redrawn without asking
    // to be. Solo lives on a fader, and a fader lives on all three of these.
    _ports: Listener<Change<PortId>>,
    _buses: Listener<Change<BusId>>,
    _dcas: Listener<Change<DcaId>>,
    soloed: bool,
}

impl Component for ClearSolo {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = ctx
            .link()
            .context::<Global>(Callback::noop())
            .expect_throw("missing global");

        let (l10n, _l10n_handle) = ctx
            .link()
            .context::<L10n>(ctx.link().callback(Msg::SetL10n))
            .expect_throw("missing l10n");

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

                // Applied as it is sent, like every mutator here, so the lamp
                // goes out on the press rather than a round trip later — and it
                // has to, since the re-broadcast that answers is attributed to
                // this browser and dropped by it.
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
                class="toolbar-solo"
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
