use std::borrow::Cow;

use api::{ChainHost, Channel, Color, ControlTarget};
use web_sys::HtmlInputElement;
use yew::prelude::*;

use crate::components::{BalanceKnob, ControlGroups, Meter, SampleSource};
use crate::gain;
use crate::knob::Knob;

const MAX_STRING: &str = "1000";
const MAX: u32 = 1000;

pub(crate) enum Msg {
    SetInput(u32),
    SetTrim(i32),
}

/// How a strip is taking part in drag-to-reorder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reorder {
    /// At rest, and available to be picked up by its name.
    Idle,
    /// The strip being dragged.
    Source,
    /// The strip the dragged one is over, and whose place it would take.
    Target,
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    #[prop_or_default]
    pub(crate) gain: f32,
    #[prop_or_default]
    pub(crate) disabled: bool,
    /// What the strip is called: the port for an input or an output, the bus
    /// for a bus, and the source for a route feeding a bus.
    #[prop_or_default]
    pub(crate) name: String,
    /// The colour the name is banded with, matching the one this port or bus is
    /// drawn in everywhere else.
    #[prop_or_default]
    pub(crate) color: Color,
    /// The colour the name is written in.
    #[prop_or_default]
    pub(crate) text_color: Color,
    /// The bus this strip feeds, when it is a route into one. A route is named
    /// after its source, so it has to say so: the controls beneath the name are
    /// the send's, not the source's.
    #[prop_or_default]
    pub(crate) feeds: Option<String>,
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
    /// Whether the sources feeding this strip are on show, when it has any to
    /// show. Only a bus does: it is the one strip other strips are
    /// summed into.
    #[prop_or_default]
    pub(crate) sources: Option<bool>,
    /// Fired when the sources button is clicked.
    #[prop_or_default]
    pub(crate) onsources: Callback<()>,
    /// How the strip takes part in drag-to-reorder, when its position is its
    /// own to choose. A route feeding a bus has none: it follows the port that
    /// feeds it.
    #[prop_or_default]
    pub(crate) reorder: Option<Reorder>,
    /// Fired when the strip is picked up by its name.
    #[prop_or_default]
    pub(crate) ondragstart: Callback<()>,
    /// Fired when the drag ends, dropped or abandoned.
    #[prop_or_default]
    pub(crate) ondragend: Callback<()>,
    /// Fired while a drag is over this strip.
    #[prop_or_default]
    pub(crate) ondragover: Callback<()>,
    /// Fired when a drag is released over this strip.
    #[prop_or_default]
    pub(crate) ondrop: Callback<()>,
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
    /// The fader and trim positions under the hand. Both answer to the pointer
    /// first and to the server second; see [`Knob`].
    gain: Knob<u32>,
    trim: Knob<i32>,
}

impl Component for Slider {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        Self {
            node: NodeRef::default(),
            trim_node: NodeRef::default(),
            gain: Knob::new(gain::from_gain(ctx.props().gain, &gain::SLIDER_STEPS)),
            trim: Knob::new(trim_knob(ctx.props().trim)),
        }
    }

    #[inline]
    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::SetInput(input) => {
                let input = input.min(MAX);

                if !self.gain.set(input) {
                    return false;
                }

                ctx.props()
                    .ongain
                    .emit(gain::to_gain(input, &gain::SLIDER_STEPS));
                // The dB readout follows the fader rather than the server, so
                // it is redrawn here rather than when the change comes back.
                true
            }
            Msg::SetTrim(knob) => {
                let knob = knob.clamp(gain::TRIM_MIN, gain::TRIM_MAX);

                if !self.trim.set(knob) {
                    return false;
                }

                ctx.props().ontrim.emit(gain::trim_to_gain(knob));
                true
            }
        }
    }

    #[inline]
    fn changed(&mut self, ctx: &Context<Self>, old: &Self::Properties) -> bool {
        let gain_moved = self
            .gain
            .offer(gain::from_gain(ctx.props().gain, &gain::SLIDER_STEPS));

        // A strip with no trim states no position, so there is nothing for the
        // knob to follow and it is left where it stands.
        let trim_moved = ctx
            .props()
            .trim
            .is_some_and(|trim| self.trim.offer(gain::trim_from_gain(trim)));

        gain_moved
            || trim_moved
            || ctx.props().trim.is_some() != old.trim.is_some()
            || ctx.props().balance != old.balance
            || ctx.props().disabled != old.disabled
            || ctx.props().name != old.name
            || ctx.props().color != old.color
            || ctx.props().text_color != old.text_color
            || ctx.props().feeds != old.feeds
            || ctx.props().channel != old.channel
            || ctx.props().sample_source != old.sample_source
            || ctx.props().channels != old.channels
            || ctx.props().mute != old.mute
            || ctx.props().solo != old.solo
            || ctx.props().analyze != old.analyze
            || ctx.props().sources != old.sources
            || ctx.props().reorder != old.reorder
            || ctx.props().chain_host != old.chain_host
            || ctx.props().plugins_open != old.plugins_open
            || ctx.props().enabled_plugins != old.enabled_plugins
            || ctx.props().control_target != old.control_target
    }

    #[inline]
    fn rendered(&mut self, _: &Context<Self>, _: bool) {
        sync(&self.node, self.gain.get());
        sync(&self.trim_node, self.trim.get());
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

        let onwheel = {
            let value = self.gain.get();

            ctx.link().batch_callback(move |e: WheelEvent| {
                if e.ctrl_key() {
                    return None;
                }

                // Shift is the fine-adjust modifier: it slows the wheel to a
                // single step rather than speeding it up.
                let delta = if e.shift_key() { 1 } else { 5 };

                let value = match e.delta_y() {
                    v if v >= 1f64 => value.saturating_sub(delta),
                    v if v <= -1f64 => value.saturating_add(delta).min(MAX),
                    _ => return None,
                };

                e.prevent_default();
                Some(Msg::SetInput(value))
            })
        };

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

        // The strips feeding a bus are revealed from the bus they are all
        // summed into, which is the only strip with anything to reveal. Every
        // other strip keeps the slot so the row of controls lines up across the
        // surface.
        let sources = match ctx.props().sources {
            Some(shown) => {
                let onsources = ctx.props().onsources.reform(|_: MouseEvent| ());
                let classes = classes!(shown.then_some("active"));

                let title = if shown {
                    "Hide the sources feeding this bus"
                } else {
                    "Show the sources feeding this bus"
                };

                html! {
                    <sources class={classes} data-test="sources" {title} onclick={onsources}>
                        <span class="icon view-columns" />
                    </sources>
                }
            }
            None => html! {
                <sources class="unavailable" aria-disabled="true" title="Only a bus has sources to show">
                    <span class="icon view-columns" />
                </sources>
            },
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

        // A bus is the one strip in its group that everything else in the
        // group passes through, so it is tinted apart from them rather than
        // being told apart by reading the labels.
        let classes = classes!(
            format!("slider-{}", ctx.props().channels),
            matches!(ctx.props().control_target, Some(ControlTarget::Bus { .. }))
                .then_some("slider-bus"),
            match ctx.props().reorder {
                Some(Reorder::Source) => Some("slider-dragging"),
                Some(Reorder::Target) => Some("slider-drop"),
                Some(Reorder::Idle) | None => None,
            }
        );

        let onmousedown = Callback::from({
            let link = ctx.link().clone();

            move |e: MouseEvent| {
                const LIMIT: f32 = 30.0;

                let slider: HtmlInputElement = e.target_unchecked_into();

                // The two fader positions worth hitting exactly are unity and
                // silence, and neither is easy to drag onto. A modifier click
                // jumps straight to one: shift for unity, ctrl to silence. Both
                // suppress the drag the click would otherwise begin.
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

        // One name per strip, and it is the name of the thing being worked: the
        // port for an input or an output, the bus for a bus strip. A route feeding
        // a bus is named after its source, which is the only case where the
        // name alone is ambiguous, so that one is marked and says what it is.
        //
        // The name doubles as the strip's drag handle. It is the one part of a
        // strip that is not itself a control, so a drag started here cannot be
        // confused with a drag of the fader or a knob.
        let ports = {
            let name = ctx.props().name.clone();

            let mut title = match &ctx.props().feeds {
                Some(bus) => format!(
                    "{name} feeding {bus} — the fader, mute and solo here are the send's, not {name}'s"
                ),
                None => name.clone(),
            };

            let movable = ctx.props().reorder.is_some();

            if movable {
                title.push_str(" — drag to reorder");
            }

            let draggable = movable.then_some("true");

            let ondragstart = {
                let ondragstart = ctx.props().ondragstart.clone();
                let name = name.clone();

                Callback::from(move |e: DragEvent| {
                    // A drag that carries nothing never starts in Firefox, so
                    // the strip puts its name on the transfer. The drop is
                    // resolved from what the mixer knows rather than read back
                    // off this, which is only here to make the drag legal.
                    if let Some(data) = e.data_transfer() {
                        data.set_effect_allowed("move");
                        _ = data.set_data("text/plain", &name);
                    }

                    ondragstart.emit(());
                })
            };

            let ondragend = ctx.props().ondragend.reform(|_: DragEvent| ());

            html! {
                <port {title} {draggable} {ondragstart} {ondragend} style={ctx.props().color.port_style(ctx.props().text_color)}>
                    <span>{name}</span>

                    if ctx.props().feeds.is_some() {
                        <span class="icon arrow-long-right" />
                    }
                </port>
            }
        };

        // A strip is a drop target over its whole area, not just its handle: the
        // name is a small thing to aim a drag at, and the strip beneath it is
        // unambiguously the place being pointed to. A strip that cannot be
        // reordered takes no listeners at all, so the browser refuses a drop on
        // it rather than swallowing one.
        let (ondragover, ondrop) = match ctx.props().reorder {
            Some(_) => {
                let ondragover = {
                    let ondragover = ctx.props().ondragover.clone();

                    Callback::from(move |e: DragEvent| {
                        // Without this the browser refuses the drop outright.
                        e.prevent_default();

                        if let Some(data) = e.data_transfer() {
                            data.set_drop_effect("move");
                        }

                        ondragover.emit(());
                    })
                };

                let ondrop = {
                    let ondrop = ctx.props().ondrop.clone();

                    Callback::from(move |e: DragEvent| {
                        e.prevent_default();
                        ondrop.emit(());
                    })
                };

                (Some(ondragover), Some(ondrop))
            }
            None => (None, None),
        };

        let unary_gain = ctx
            .link()
            .callback(|_: MouseEvent| Msg::SetInput(gain::UNARY));
        let gain_display = format!(
            "{} dB",
            gain::to_db(gain::to_gain(self.gain.get(), &gain::SLIDER_STEPS))
        );

        // A trim knob only appears where a trim exists — at the head of an input
        // port's strip. It is horizontal and detented at unity, so a glance
        // tells a corrected source from an untouched one.
        let trim = ctx.props().trim.is_some().then(|| {
            let oninput = ctx.link().callback(|e: InputEvent| {
                let input: HtmlInputElement = e.target_unchecked_into();
                Msg::SetTrim(str::parse::<i32>(&input.value()).unwrap_or(0))
            });

            let onwheel = {
                let value = self.trim.get();

                ctx.link().batch_callback(move |e: WheelEvent| {
                    if e.ctrl_key() {
                        return None;
                    }

                    // A tenth of a dB per notch is too fine to aim with, so the
                    // wheel steps whole dB, or five at a time with shift.
                    let delta = if e.shift_key() { 50 } else { 10 };

                    let value = match e.delta_y() {
                        v if v >= 1f64 => value - delta,
                        v if v <= -1f64 => value + delta,
                        _ => return None,
                    };

                    e.prevent_default();
                    Some(Msg::SetTrim(value))
                })
            };

            let onreset = ctx.link().callback(|_: MouseEvent| Msg::SetTrim(0));
            let trim_display = format!("{} dB", gain::to_trim_db(self.trim.get()));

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
            <slider data-test="slider" data-target-type={data_target_type} class={classes} {ondragover} {ondrop}>
                {ports}

                {config}
                {sources}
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

/// The knob position a trim prop stands at, unity for a strip that has no trim.
#[inline]
fn trim_knob(trim: Option<f32>) -> i32 {
    trim.map(gain::trim_from_gain).unwrap_or(0)
}

/// Push an owned position into a range element.
///
/// A range input's DOM value does not follow its `value` attribute once the
/// user has touched it, so every control on the strip is driven imperatively.
fn sync(node: &NodeRef, value: impl ToString) {
    let Some(input) = node.cast::<HtmlInputElement>() else {
        return;
    };

    let value = value.to_string();

    // Writing a value the element already holds is not free: it moves the
    // thumb, and doing that under a pointer that is dragging it interrupts the
    // drag.
    if input.value() != value {
        input.set_value(&value);
    }
}
