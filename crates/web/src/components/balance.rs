use web_sys::HtmlInputElement;
use yew::prelude::*;

use crate::gain;
use crate::knob::Knob;

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    /// The current balance, from -1 (fully left) through 0 (centred) to +1
    /// (fully right).
    pub(crate) balance: f32,
    #[prop_or_default]
    pub(crate) disabled: bool,
    /// Fired when the knob moves, with the desired balance.
    #[prop_or_default]
    pub(crate) onbalance: Callback<f32>,
    #[prop_or_default]
    pub(crate) class: Classes,
}

/// A balance knob: a two-sided slider detented at the centre, with a readout
/// that recentres when clicked.
///
/// Balance only means something where there are two channels to sit between, so
/// callers render this only for a target that has them.
pub(crate) struct BalanceKnob {
    node: NodeRef,
    /// The position under the hand. The knob answers to the pointer first and
    /// to the server second; see [`Knob`].
    balance: Knob<i32>,
}

pub(crate) enum Msg {
    Set(i32),
}

impl Component for BalanceKnob {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        Self {
            node: NodeRef::default(),
            balance: Knob::new(gain::balance_from_value(ctx.props().balance)),
        }
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::Set(knob) => {
                let knob = knob.clamp(gain::BALANCE_MIN, gain::BALANCE_MAX);

                if !self.balance.set(knob) {
                    return false;
                }

                ctx.props().onbalance.emit(gain::balance_to_value(knob));
                // The readout follows the knob rather than the server, so it
                // is redrawn here rather than when the change comes back.
                true
            }
        }
    }

    fn changed(&mut self, ctx: &Context<Self>, old: &Self::Properties) -> bool {
        let moved = self
            .balance
            .offer(gain::balance_from_value(ctx.props().balance));

        moved || ctx.props().disabled != old.disabled || ctx.props().class != old.class
    }

    fn rendered(&mut self, _: &Context<Self>, _: bool) {
        self.sync();
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let oninput = ctx.link().callback(|e: InputEvent| {
            let input: HtmlInputElement = e.target_unchecked_into();
            Msg::Set(str::parse::<i32>(&input.value()).unwrap_or(0))
        });

        let onwheel = {
            let knob = self.balance.get();

            ctx.link().batch_callback(move |e: WheelEvent| {
                if e.ctrl_key() {
                    return None;
                }

                let delta = if e.shift_key() { 10 } else { 1 };

                let knob = match e.delta_y() {
                    v if v >= 1f64 => knob - delta,
                    v if v <= -1f64 => knob + delta,
                    _ => return None,
                };

                e.prevent_default();
                Some(Msg::Set(knob))
            })
        };

        let oncentre = ctx.link().callback(|_: MouseEvent| Msg::Set(0));
        let label = gain::to_balance_label(self.balance.get()).to_string();

        html! {
            <balance class={&ctx.props().class} data-test="balance" title="Balance between the left and right channels">
                <span class="balance-label">{"BAL"}</span>
                <span class="balance-value clickable" title="Click to centre" onclick={oncentre}>
                    {label}
                </span>
                <input
                    ref={&self.node}
                    class="balance"
                    type="range"
                    min={gain::BALANCE_MIN.to_string()}
                    max={gain::BALANCE_MAX.to_string()}
                    disabled={ctx.props().disabled}
                    {onwheel}
                    {oninput} />
            </balance>
        }
    }
}

impl BalanceKnob {
    /// Push the owned position into the range element.
    ///
    /// A range input's DOM value does not follow its `value` attribute once the
    /// user has touched it, so the knob is driven imperatively, exactly like the
    /// fader and the trim knob.
    fn sync(&self) {
        let Some(input) = self.node.cast::<HtmlInputElement>() else {
            return;
        };

        let value = self.balance.get().to_string();

        // Writing a value the element already holds is not free: it moves the
        // thumb, and doing that under a pointer that is dragging it interrupts
        // the drag.
        if input.value() != value {
            input.set_value(&value);
        }
    }
}
