use web_sys::HtmlInputElement;
use yew::prelude::*;

use crate::gain;

const MAX_STRING: &str = "1000";
const MAX: u32 = 1000;

pub(crate) enum Msg {
    SetInput(u32),
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    #[prop_or_default]
    pub(crate) onvolume: Callback<f32>,
}

pub(crate) struct Slider {
    value: u32,
}

impl Component for Slider {
    type Message = Msg;
    type Properties = Props;

    fn create(_: &Context<Self>) -> Self {
        Self { value: 0 }
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::SetInput(input) => {
                let value = crate::gain::to_gain(input, &gain::SLIDER_STEPS);
                let _ = crate::gain::from_gain(value, &gain::SLIDER_STEPS);
                ctx.props().onvolume.emit(value);
            }
        }

        false
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let oninput = Callback::from({
            let link = ctx.link().clone();

            move |e: InputEvent| {
                let input: HtmlInputElement = e.target_unchecked_into();

                let Ok(value) = str::parse::<u32>(&input.value()) else {
                    return;
                };

                link.send_message(Msg::SetInput(value))
            }
        });

        let onchange = Callback::from({
            let link = ctx.link().clone();

            move |e: Event| {
                let input: HtmlInputElement = e.target_unchecked_into();

                let Ok(value) = str::parse::<u32>(&input.value()) else {
                    return;
                };

                link.send_message(Msg::SetInput(value));
            }
        });

        let onwheel = Callback::from({
            let link = ctx.link().clone();

            move |e: WheelEvent| {
                let input: HtmlInputElement = e.target_unchecked_into();

                let Ok(mut value) = str::parse::<u32>(&input.value()) else {
                    return;
                };

                if e.ctrl_key() {
                    return;
                }

                let delta = if e.shift_key() { 5 } else { 1 };

                match e.delta_y() {
                    v if v >= 1f64 => {
                        value = value.saturating_sub(delta);
                    }
                    v if v <= -1f64 => {
                        value = value.saturating_add(delta).min(MAX);
                    }
                    _ => {
                        return;
                    }
                }

                e.prevent_default();
                link.send_message(Msg::SetInput(value));
                let value = value.to_string();
                input.set_value(&value);
            }
        });

        html! {
            <div class="rows rows-center rows-sgap">
                <button class="btn btn-square btn-mute">{"MUTE"}</button>
                <button class="btn btn-square btn-solo">{"SOLO"}</button>

                <section class="columns">
                    <input class="slider" type="range" orient="vertical" min="0" max={MAX_STRING} value={self.value.to_string()} {onwheel} {oninput} {onchange} />
                </section>
            </div>
        }
    }
}
