use api::Channel;
use web_sys::HtmlInputElement;
use yew::prelude::*;

use crate::components::Levels;
use crate::gain;

const MAX_STRING: &str = "1000";
const MAX: u32 = 1000;

pub(crate) enum Msg {
    SetInput(u32),
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    #[prop_or_default]
    pub(crate) ongain: Callback<f32>,
    #[prop_or_default]
    pub(crate) gain: f32,
    #[prop_or_default]
    pub(crate) disabled: bool,
    #[prop_or_default]
    pub(crate) from: String,
    #[prop_or_default]
    pub(crate) to: Option<String>,
    #[prop_or_default]
    pub(crate) channel: Channel,
    #[prop_or_default]
    pub(crate) sample: f32,
    #[prop_or_default]
    pub(crate) mute: bool,
    #[prop_or_default]
    pub(crate) solo: bool,
    #[prop_or_default]
    pub(crate) onmute: Callback<bool>,
    #[prop_or_default]
    pub(crate) onsolo: Callback<bool>,
}

pub(crate) struct Slider {
    node: NodeRef,
}

impl Component for Slider {
    type Message = Msg;
    type Properties = Props;

    fn create(_: &Context<Self>) -> Self {
        Self {
            node: NodeRef::default(),
        }
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::SetInput(input) => {
                let value = gain::to_gain(input, &gain::SLIDER_STEPS);
                ctx.props().ongain.emit(value);
            }
        }

        false
    }

    fn changed(&mut self, ctx: &Context<Self>, old: &Self::Properties) -> bool {
        if old.gain != ctx.props().gain {
            if let Some(input) = self.node.cast::<HtmlInputElement>() {
                let value = gain::from_gain(ctx.props().gain, &gain::SLIDER_STEPS);
                let value = value.to_string();
                input.set_value(&value);
            }
        }

        true
    }

    fn rendered(&mut self, ctx: &Context<Self>, _: bool) {
        if let Some(input) = self.node.cast::<HtmlInputElement>() {
            let value = gain::from_gain(ctx.props().gain, &gain::SLIDER_STEPS);
            let value = value.to_string();
            input.set_value(&value);
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let oninput = Callback::from({
            let link = ctx.link().clone();

            move |e: InputEvent| {
                let input: HtmlInputElement = e.target_unchecked_into();

                let Ok(value) = str::parse::<u32>(&input.value()) else {
                    return;
                };

                e.prevent_default();
                link.send_message(Msg::SetInput(value));
            }
        });

        let onchange = Callback::from({
            let link = ctx.link().clone();

            move |e: Event| {
                let input: HtmlInputElement = e.target_unchecked_into();

                let Ok(value) = str::parse::<u32>(&input.value()) else {
                    return;
                };

                e.prevent_default();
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

        let mute = ctx.props().mute;
        let solo = ctx.props().solo;

        let mute_classes = classes!(
            "btn",
            "btn-square",
            "btn-mute",
            "blink-active",
            mute.then_some("active")
        );
        let solo_classes = classes!(
            "btn",
            "btn-square",
            "btn-solo",
            "blink-active",
            solo.then_some("active")
        );

        let onmute = ctx.props().onmute.reform(move |_: MouseEvent| !mute);
        let onsolo = ctx.props().onsolo.reform(move |_: MouseEvent| !solo);

        let to = ctx.props().to.as_ref().map(|to| {
            html! {
                <>
                    <span class="text text-m">{"🡇"}</span>
                    <span class="text text-sm">{to}</span>
                </>
            }
        });

        html! {
            <div class="slider rows center gap-xs">
                <section class="rows rows-center gap-m">
                    <span class="text text-sm">{ctx.props().from.clone()}</span>
                    {to}
                </section>

                <span class={mute_classes} onclick={onmute}>{"MUTE"}</span>
                <span class={solo_classes} onclick={onsolo}>{"SOLO"}</span>
                <span class="btn btn-xs channel">{ctx.props().channel.as_repr()}</span>

                <section class="columns">
                    <Levels class="slider-adjust" sample={ctx.props().sample} />

                    <input
                        ref={&self.node}
                        class="gain"
                        type="range"
                        min="0"
                        max={MAX_STRING}
                        disabled={ctx.props().disabled}
                        {onwheel}
                        {oninput}
                        {onchange} />
                </section>
            </div>
        }
    }
}
