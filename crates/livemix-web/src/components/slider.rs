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
    #[prop_or_default]
    pub(crate) volume: f32,
    #[prop_or_default]
    pub(crate) disabled: bool,
    #[prop_or_default]
    pub(crate) title: String,
    #[prop_or_default]
    pub(crate) gain: f32,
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
                let value = crate::gain::to_gain(input, &gain::SLIDER_STEPS);
                ctx.props().onvolume.emit(value);
            }
        }

        false
    }

    fn changed(&mut self, ctx: &Context<Self>, old: &Self::Properties) -> bool {
        if old.volume != ctx.props().volume {
            if let Some(input) = self.node.cast::<HtmlInputElement>() {
                let value = crate::gain::from_gain(ctx.props().volume, &gain::SLIDER_STEPS);
                let value = value.to_string();
                input.set_value(&value);
            }
        }

        true
    }

    fn rendered(&mut self, ctx: &Context<Self>, _: bool) {
        if let Some(input) = self.node.cast::<HtmlInputElement>() {
            let value = crate::gain::from_gain(ctx.props().volume, &gain::SLIDER_STEPS);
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

        let mut gain =
            100f32 - gain::from_gain(ctx.props().gain, &gain::SLIDER_STEPS) as f32 / 10.0;

        if gain < 0.0 {
            gain = 0.0;
        }

        let mute = ctx.props().mute;
        let solo = ctx.props().solo;

        let mute_classes = classes!(
            "btn",
            "square",
            "mute",
            "blink-active",
            mute.then_some("active")
        );
        let solo_classes = classes!(
            "btn",
            "square",
            "solo",
            "blink-active",
            solo.then_some("active")
        );

        let onmute = ctx.props().onmute.reform(move |_: MouseEvent| !mute);
        let onsolo = ctx.props().onsolo.reform(move |_: MouseEvent| !solo);

        html! {
            <div class="slider rows center gap-xs">
                <button class="btn disabled square title">{ctx.props().title.clone()}</button>
                <button class={mute_classes} onclick={onmute}>{"MUTE"}</button>
                <button class={solo_classes} onclick={onsolo}>{"SOLO"}</button>

                <section class="columns">
                    <div class="levels">
                        <div class="levels-cover" style={format!("height: {gain}%")}></div>
                    </div>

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
