use std::borrow::Cow;

use api::{ChainHost, Channel, Color, ControlTarget};
use web_sys::HtmlInputElement;
use yew::prelude::*;

use crate::components::{BalanceKnob, ControlGroups, Meter, SampleSource};
use crate::gain;

const MAX_STRING: &str = "1000";
const MAX: u32 = 1000;

pub(crate) enum Msg {
    SetInput(u32),
    SetTrim(i32),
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
    /// The target's input trim, as a linear gain, when it has one. Only an input
    /// port does: trim is the head of a capture channel strip.
    #[prop_or_default]
    pub(crate) trim: Option<f32>,
    /// The target's balance, when it has one. Only a stereo target does.
    #[prop_or_default]
    pub(crate) balance: Option<f32>,
    #[prop_or_default]
    pub(crate) ongain: Callback<f32>,
    /// Fired when the trim knob moves, with the desired linear gain.
    #[prop_or_default]
    pub(crate) ontrim: Callback<f32>,
    /// Fired when the balance knob moves, with the desired balance.
    #[prop_or_default]
    pub(crate) onbalance: Callback<f32>,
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
    /// The plugin chain this fader sits in the middle of, when it has one. A
    /// bus route does not: it is a signal on its way through, not a place
    /// processing can be inserted.
    #[prop_or_default]
    pub(crate) chain_host: Option<ChainHost>,
    /// Whether the plugin window for [`Self::chain_host`] is currently open.
    #[prop_or_default]
    pub(crate) plugins_open: bool,
    /// Number of effects currently engaged (not bypassed) on the chain host.
    #[prop_or_default]
    pub(crate) enabled_plugins: usize,
    /// Fired when the plugin ("FX") button is clicked.
    #[prop_or_default]
    pub(crate) onplugins: Callback<()>,
    #[prop_or_default]
    pub(crate) control_target: Option<ControlTarget>,
}

pub(crate) struct Slider {
    node: NodeRef,
    trim_node: NodeRef,
}

impl Component for Slider {
    type Message = Msg;
    type Properties = Props;

    fn create(_: &Context<Self>) -> Self {
        Self {
            node: NodeRef::default(),
            trim_node: NodeRef::default(),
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
            Msg::SetTrim(knob) => {
                ctx.props().ontrim.emit(gain::trim_to_gain(knob));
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

        if old.trim != ctx.props().trim {
            self.sync_trim(ctx);
        }

        ctx.props().gain != old.gain
            || ctx.props().trim != old.trim
            || ctx.props().balance != old.balance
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
            || ctx.props().chain_host != old.chain_host
            || ctx.props().plugins_open != old.plugins_open
            || ctx.props().enabled_plugins != old.enabled_plugins
            || ctx.props().control_target != old.control_target
    }

    #[inline]
    fn rendered(&mut self, ctx: &Context<Self>, _: bool) {
        if let Some(input) = self.node.cast::<HtmlInputElement>() {
            let value = gain::from_gain(ctx.props().gain, &gain::SLIDER_STEPS);
            let value = value.to_string();
            input.set_value(&value);
        }

        self.sync_trim(ctx);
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

        // The same icon the global settings dialog is opened with, so "this
        // opens settings" looks the same wherever it appears.
        let config = html! {
            <config data-test="config" title="Configure metering & routing" onclick={onconfig}>
                <span class="icon adjustments-vertical" />
            </config>
        };

        // A fader with no chain host has no inserts to open: a bus route is a
        // signal passing through, not somewhere processing can sit.
        let plugins = match ctx.props().chain_host {
            Some(_) => {
                let onplugins = {
                    let onplugins = ctx.props().onplugins.clone();
                    Callback::from(move |_: MouseEvent| onplugins.emit(()))
                };

                let classes = classes!(
                    "plugin-toggle",
                    ctx.props().plugins_open.then_some("active")
                );
                let count = ctx.props().enabled_plugins;
                let title = format!(
                    "Plugin chain — {count} enabled effect{}",
                    if count == 1 { "" } else { "s" }
                );

                html! {
                    <plugins class={classes} data-test="plugins" {title} onclick={onplugins}>
                        <span>{"FX"}</span>
                        <span class="plugin-count">{count}</span>
                    </plugins>
                }
            }
            None => html! {
                <plugins class="plugin-toggle unavailable" aria-disabled="true" title="Plugins are not available on this route">
                    {"FX"}
                </plugins>
            },
        };

        // Generate data-test attributes for slider root based on control target
        let data_target_type = match ctx.props().control_target {
            Some(ControlTarget::Port { .. }) => "port",
            Some(ControlTarget::BusInput { .. }) => "bus-input",
            Some(ControlTarget::Bus { .. }) => "bus",
            _ => "unknown",
        };

        // A bus master is the one strip in its group that everything else in the
        // group passes through, so it is tinted apart from them rather than
        // being told apart by reading the labels.
        let classes = classes!(
            format!("slider-{}", ctx.props().channels),
            matches!(ctx.props().control_target, Some(ControlTarget::Bus { .. }))
                .then_some("slider-master")
        );

        let onmousedown = Callback::from({
            let link = ctx.link().clone();

            move |e: MouseEvent| {
                const LIMIT: f32 = 30.0;

                let slider: HtmlInputElement = e.target_unchecked_into();

                // The two fader positions worth hitting exactly are unity and
                // silence, and neither is easy to drag onto. A modifier click
                // jumps straight to one: shift for unity, ctrl to silence.
                // Both suppress the drag the click would otherwise begin, and
                // set the element directly so the fader moves now rather than
                // when the change comes back from the server.
                let snap = if e.shift_key() {
                    Some(gain::UNARY)
                } else if e.ctrl_key() {
                    Some(0)
                } else {
                    None
                };

                if let Some(value) = snap {
                    e.prevent_default();
                    link.send_message(Msg::SetInput(value));
                    slider.set_value(&value.to_string());
                    return;
                }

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

        // A trim knob only appears where a trim exists — at the head of an input
        // port's strip. It is horizontal and detented at unity, so a glance
        // tells a corrected source from an untouched one.
        let trim = ctx.props().trim.map(|trim| {
            let oninput = ctx.link().callback(|e: InputEvent| {
                let input: HtmlInputElement = e.target_unchecked_into();
                Msg::SetTrim(str::parse::<i32>(&input.value()).unwrap_or(0))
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

                    // A tenth of a dB per notch is too fine to aim with, so the
                    // wheel steps whole dB, or five at a time with shift.
                    let delta = if e.shift_key() { 50 } else { 10 };

                    let value = match e.delta_y() {
                        v if v >= 1f64 => value - delta,
                        v if v <= -1f64 => value + delta,
                        _ => return,
                    };

                    let value = value.clamp(gain::TRIM_MIN, gain::TRIM_MAX);

                    e.prevent_default();
                    link.send_message(Msg::SetTrim(value));
                    input.set_value(&value.to_string());
                }
            });

            let onreset = ctx.link().callback(|_: MouseEvent| Msg::SetTrim(0));
            let trim_display = format!("{} dB", gain::to_trim_db(trim));

            html! {
                <trim data-test="trim" title="Input trim: applied ahead of the meter and the fader">
                    <span class="trim-label">{"TRIM"}</span>
                    <span class="trim-value clickable" title="Click to reset to 0 dB" onclick={onreset}>
                        {trim_display}
                    </span>
                    <input
                        ref={&self.trim_node}
                        class="trim"
                        type="range"
                        min={gain::TRIM_MIN.to_string()}
                        max={gain::TRIM_MAX.to_string()}
                        disabled={ctx.props().disabled}
                        {onwheel}
                        {oninput} />
                </trim>
            }
        }).unwrap_or_else(|| html! {
            <trim class="unavailable" aria-disabled="true" title="Input trim is not available here">
                <span class="trim-label">{"TRIM"}</span>
                <span class="trim-value">{"—"}</span>
                <input class="trim" type="range" min="0" max="1" disabled=true />
            </trim>
        });

        // A balance knob only appears on a stereo target, which is the only kind
        // with two sides to sit between.
        let balance = ctx
            .props()
            .balance
            .map(|balance| {
                html! {
                    <BalanceKnob
                        {balance}
                        disabled={ctx.props().disabled}
                        onbalance={ctx.props().onbalance.clone()} />
                }
            })
            .unwrap_or_else(|| {
                html! {
                    <BalanceKnob balance={0.0} disabled=true class="unavailable" />
                }
            });

        let control_groups = match ctx.props().control_target {
            Some(target) => html! { <ControlGroups {target} /> },
            None => html! {
                <control-group class="unavailable" aria-disabled="true">
                    <div class="btn-group">
                        <div class="btn">
                            <span class="icon link" />
                        </div>
                    </div>
                </control-group>
            },
        };

        html! {
            <slider data-test="slider" data-target-type={data_target_type} class={classes}>
                <ports>
                    {from}
                    <span class="connect">
                        <span class="icon arrow-down"></span>
                    </span>
                    {to}
                </ports>

                {config}
                {plugins}
                {trim}
                {balance}

                <channel>{channel}</channel>
                <mute class={mute_classes} data-test="mute" onclick={onmute}>{"MUTE"}</mute>
                <solo class={solo_classes} data-test="solo" onclick={onsolo}>{"SOLO"}</solo>

                {control_groups}

                <span class="gain-value clickable" onclick={unary_gain}>{gain_display}</span>

                <controls>
                    <Meter sample_source={ctx.props().sample_source} channel={0} />

                    <input
                        ref={&self.node}
                        class="thumb"
                        type="range"
                        min="0"
                        max={MAX_STRING}
                        disabled={ctx.props().disabled}
                        {onwheel}
                        {oninput}
                        {onchange}
                        {onmousedown} />

                    if ctx.props().channels > 1 {
                        <Meter sample_source={ctx.props().sample_source} channel={1} />
                    }
                </controls>

                // The analyzer reads what the meter beside the fader reads, so
                // its toggle sits under them rather than up among the controls
                // that shape the signal on the way in.
                <analyze class={analyze_classes} data-test="analyze" title="Toggle realtime analyzer (RTA)" onclick={onanalyze}>
                    <span class="icon chart-bar" />
                </analyze>
            </slider>
        }
    }
}

impl Slider {
    /// Push the trim prop into the range element.
    ///
    /// A range input's DOM value does not follow its `value` attribute once the
    /// user has touched it, so the knob is driven imperatively, exactly like the
    /// fader beside it.
    fn sync_trim(&self, ctx: &Context<Self>) {
        let Some(trim) = ctx.props().trim else {
            return;
        };

        let Some(input) = self.trim_node.cast::<HtmlInputElement>() else {
            return;
        };

        input.set_value(&gain::trim_from_gain(trim).to_string());
    }
}
