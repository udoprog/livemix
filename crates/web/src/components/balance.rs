use web_sys::HtmlInputElement;
use yew::prelude::*;

use crate::gain;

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
    /// Extra classes for the wrapper, so a strip and a bus header can size the
    /// same control differently.
    #[prop_or_default]
    pub(crate) class: Classes,
}

/// A balance knob: a two-sided slider detented at the centre, with a readout
/// that recentres when clicked.
///
/// Only a stereo target has sides to balance, so callers render this only for
/// one; there is nothing sensible for it to do on a mono signal.
pub(crate) struct BalanceKnob {
    node: NodeRef,
}

pub(crate) enum Msg {
    Set(i32),
}

impl Component for BalanceKnob {
    type Message = Msg;
    type Properties = Props;

    fn create(_: &Context<Self>) -> Self {
        Self {
            node: NodeRef::default(),
        }
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::Set(knob) => {
                ctx.props().onbalance.emit(gain::balance_to_value(knob));
                false
            }
        }
    }

    fn changed(&mut self, ctx: &Context<Self>, old: &Self::Properties) -> bool {
        if old.balance != ctx.props().balance {
            self.sync(ctx);
        }

        ctx.props().balance != old.balance
            || ctx.props().disabled != old.disabled
            || ctx.props().class != old.class
    }

    fn rendered(&mut self, ctx: &Context<Self>, _: bool) {
        self.sync(ctx);
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let oninput = ctx.link().callback(|e: InputEvent| {
            let input: HtmlInputElement = e.target_unchecked_into();
            Msg::Set(str::parse::<i32>(&input.value()).unwrap_or(0))
        });

        let onwheel = Callback::from({
            let link = ctx.link().clone();

            move |e: WheelEvent| {
                let input: HtmlInputElement = e.target_unchecked_into();

                let Ok(value) = str::parse::<i32>(&input.value()) else {
                    return;
                };

                if e.ctrl_key() {
                    return;
                }

                let delta = if e.shift_key() { 10 } else { 1 };

                let value = match e.delta_y() {
                    v if v >= 1f64 => value - delta,
                    v if v <= -1f64 => value + delta,
                    _ => return,
                };

                let value = value.clamp(gain::BALANCE_MIN, gain::BALANCE_MAX);

                e.prevent_default();
                link.send_message(Msg::Set(value));
                input.set_value(&value.to_string());
            }
        });

        let oncentre = ctx.link().callback(|_: MouseEvent| Msg::Set(0));
        let label = gain::to_balance_label(ctx.props().balance).to_string();

        let class = classes!("balance", ctx.props().class.clone());

        html! {
            <balance {class} data-test="balance" title="Balance between the left and right channels">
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
    /// Push the balance prop into the range element.
    ///
    /// A range input's DOM value does not follow its `value` attribute once the
    /// user has touched it, so the knob is driven imperatively, exactly like the
    /// fader and the trim knob.
    fn sync(&self, ctx: &Context<Self>) {
        let Some(input) = self.node.cast::<HtmlInputElement>() else {
            return;
        };

        input.set_value(&gain::balance_from_value(ctx.props().balance).to_string());
    }
}
