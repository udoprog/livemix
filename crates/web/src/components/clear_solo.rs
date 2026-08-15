//! The warning that something is soloed, and the one press that ends it.
//!
//! **Solo is the one control that changes what you hear without being anywhere
//! near what you are looking at.** A send soloed on a bus three windows ago goes
//! on dimming the whole mix, and nothing on the surface in front of you says so
//! — the strip that is doing it may not be drawn at all, in this session or in
//! this mixer. Every desk that has ever shipped answers this the same way, with
//! a lamp that will not be ignored.
//!
//! So it lives in the status bar, which is the one thing on screen whatever
//! window is up, and it **blinks**: a steady light is furniture within a minute,
//! and the point of this one is to be noticed by somebody who has forgotten they
//! pressed anything.
//!
//! It is drawn only while something is soloed. A permanently present button
//! reading "Clear Solo" would be a control for a state that is usually not the
//! case, and the eye stops seeing it — which is the same failure as not having
//! it.

use api::{BusId, DcaId, PortId};
use wasm_bindgen::UnwrapThrowExt;
use yew::prelude::*;

use crate::Global;
use crate::l10n::L10n;
use crate::state::{Change, Listener};

pub(crate) enum Msg {
    SetL10n(L10n),
    /// A fader moved somewhere, which is the only thing that can change this.
    Changed,
    Clear,
}

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    /// Whether the connection is up. A press that cannot be sent is one that
    /// would leave the lamp on with nothing having happened.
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
    /// What was last drawn, so a fader moving anywhere does not redraw the
    /// status bar sixty times a drag for an answer that has not changed.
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
                class="status-solo"
                data-test="clear-solo"
                disabled={!ctx.props().ready}
                title={self.l10n.text("status-clear-solo-hint")}
                onclick={ctx.link().callback(|_: MouseEvent| Msg::Clear)}
            >
                {self.l10n.text("status-clear-solo")}
            </button>
        }
    }
}
