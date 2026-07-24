use std::borrow::Cow;

use api::{Channel, Color, ControlTarget};
use web_sys::HtmlInputElement;
use yew::prelude::*;

use crate::components::{ControlGroups, Levels, SampleSource};
use crate::gain;

const MAX_STRING: &str = "1000";
const MAX: u32 = 1000;

pub(crate) enum Msg {
    SetInput(u32),
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    #[prop_or_default]
    pub(crate) gain: f32,
    #[prop_or_default]
    pub(crate) disabled: bool,
    #[prop_or_default]
    pub(crate) from: Option<String>,
    #[prop_or_default]
    pub(crate) from_color: Color,
    #[prop_or_default]
    pub(crate) to: Option<String>,
    #[prop_or_default]
    pub(crate) to_color: Color,
    #[prop_or_default]
    pub(crate) channel: Channel,
    #[prop_or_default]
    pub(crate) sample_source: SampleSource,
    /// How many channels the target has, one meter each: a stereo port or bus
    /// route shows a pair of meters beside this single fader.
    #[prop_or(1)]
    pub(crate) channels: usize,
    #[prop_or_default]
    pub(crate) mute: bool,
    #[prop_or_default]
    pub(crate) solo: bool,
    /// Whether spectrum analysis is enabled for this slider's target.
    #[prop_or_default]
    pub(crate) analyze: bool,
    #[prop_or_default]
    pub(crate) ongain: Callback<f32>,
    #[prop_or_default]
    pub(crate) onmute: Callback<bool>,
    #[prop_or_default]
    pub(crate) onsolo: Callback<bool>,
    /// Fired when the analysis toggle is clicked, with the desired state.
    #[prop_or_default]
    pub(crate) onanalyze: Callback<bool>,
    /// Fired when the configuration ("CFG") button is clicked.
    #[prop_or_default]
    pub(crate) onconfig: Callback<()>,
    #[prop_or_default]
    pub(crate) control_target: Option<ControlTarget>,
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

    #[inline]
    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::SetInput(input) => {
                let value = gain::to_gain(input, &gain::SLIDER_STEPS);
                ctx.props().ongain.emit(value);
                false
            }
        }
    }

    #[inline]
    fn changed(&mut self, ctx: &Context<Self>, old: &Self::Properties) -> bool {
        if old.gain != ctx.props().gain {
            if let Some(input) = self.node.cast::<HtmlInputElement>() {
                let value = gain::from_gain(ctx.props().gain, &gain::SLIDER_STEPS);
                let value = value.to_string();
                input.set_value(&value);
            }
        }

        ctx.props().gain != old.gain
            || ctx.props().disabled != old.disabled
            || ctx.props().from != old.from
            || ctx.props().from_color != old.from_color
            || ctx.props().to != old.to
            || ctx.props().to_color != old.to_color
            || ctx.props().channel != old.channel
            || ctx.props().sample_source != old.sample_source
            || ctx.props().channels != old.channels
            || ctx.props().mute != old.mute
            || ctx.props().solo != old.solo
            || ctx.props().analyze != old.analyze
    }

    #[inline]
    fn rendered(&mut self, ctx: &Context<Self>, _: bool) {
        if let Some(input) = self.node.cast::<HtmlInputElement>() {
            let value = gain::from_gain(ctx.props().gain, &gain::SLIDER_STEPS);
            let value = value.to_string();
            input.set_value(&value);
        }
    }

    #[inline]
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
        let analyze = ctx.props().analyze;

        let mute_classes = classes!(mute.then_some("active"));
        let solo_classes = classes!(solo.then_some("active"));
        let analyze_classes = classes!(analyze.then_some("active"));

        let onmute = ctx.props().onmute.reform(move |_: MouseEvent| !mute);
        let onsolo = ctx.props().onsolo.reform(move |_: MouseEvent| !solo);
        let onanalyze = ctx.props().onanalyze.reform(move |_: MouseEvent| !analyze);

        let onconfig = ctx.props().onconfig.reform(|_: MouseEvent| ());

        // A stereo target has no single channel mapping of its own — it is a
        // left/right pair — so it is labelled as one.
        let channel = if ctx.props().channels > 1 {
            Cow::Borrowed("L/R")
        } else {
            ctx.props().channel.as_repr()
        };

        let config = html! {
            <config data-test="config" title="Configure metering & routing" onclick={onconfig}>{"CFG"}</config>
        };

        // Generate data-test attributes for slider root based on control target
        let data_target_type = match ctx.props().control_target {
            Some(ControlTarget::Port { .. }) => "port",
            Some(ControlTarget::BusLink { .. }) => "bus-link",
            _ => "unknown",
        };

        let onmousedown = Callback::from(|e: MouseEvent| {
            const LIMIT: f32 = 30.0;

            let slider: HtmlInputElement = e.target_unchecked_into();

            let value = slider.value();
            let min = slider.min();
            let max = slider.max();

            let (Ok(value), Ok(min), Ok(max)) = (
                str::parse::<f32>(&value),
                str::parse::<f32>(&min),
                str::parse::<f32>(&max),
            ) else {
                return;
            };

            let client_height = slider.client_height() as f32;
            let offset_y = client_height - e.offset_y() as f32;
            let at = client_height * (value - min) / (max - min);

            if offset_y > at + LIMIT {
                e.prevent_default();
            }
        });

        let from = ctx.props().from.as_ref().map(|name| {
            let from_style = ctx.props().from_color.border_style();

            html! {
                <span class="port-color from" style={from_style}>{name.clone()}</span>
            }
        });

        let to = ctx.props().to.as_ref().map(|name| {
            let to_style = ctx.props().to_color.border_style();

            html! {
                <span class="port-color to" style={to_style}>{name.clone()}</span>
            }
        });

        let from = match from {
            Some(from) => from,
            None => html!(<span class="port-color from">{"IN"}</span>),
        };

        let to = match to {
            Some(to) => to,
            None => html!(<span class="port-color to">{"OUT"}</span>),
        };

        let unary_gain = ctx
            .link()
            .callback(|_: MouseEvent| Msg::SetInput(gain::UNARY));
        let gain_display = format!("{} dB", gain::to_db(ctx.props().gain));

        html! {
            <slider class="rows center" data-test="slider" data-target-type={data_target_type}>
                {config}

                <ports>
                    {from}
                    <span class="connect">
                        <span class="icon arrow-down"></span>
                    </span>
                    {to}
                </ports>

                <channel>{channel}</channel>
                <mute class={mute_classes} data-test="mute" onclick={onmute}>{"MUTE"}</mute>
                <solo class={solo_classes} data-test="solo" onclick={onsolo}>{"SOLO"}</solo>
                <analyze class={analyze_classes} data-test="analyze" title="Toggle realtime analyzer (RTA)" onclick={onanalyze}>{"RTA"}</analyze>

                {for ctx.props().control_target.map(|target| {
                    html! {
                        <ControlGroups {target} />
                    }
                })}

                <span class="gain-value clickable" onclick={unary_gain}>{gain_display}</span>

                <section class="knob">
                    <Levels
                        class="adjust"
                        sample_source={ctx.props().sample_source}
                        channels={ctx.props().channels} />

                    <input
                        ref={&self.node}
                        class="gain"
                        type="range"
                        min="0"
                        max={MAX_STRING}
                        disabled={ctx.props().disabled}
                        {onwheel}
                        {oninput}
                        {onchange}
                        {onmousedown} />
                </section>
            </slider>
        }
    }
}
