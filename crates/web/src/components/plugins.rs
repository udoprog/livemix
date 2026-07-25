//! The plugin window: a host's two chains, and the controls of one slot.
//!
//! Every control on screen is generated from the plugin's parameter descriptor
//! rather than written out per plugin, so a parameter cannot exist in the audio
//! engine without appearing here, or appear here without existing there.

use api::{ChainHost, Insertion, PluginId, PluginKind};
use dsp::{ParamDesc, Unit};
use musli_web::web03::prelude::*;
use wasm_bindgen::UnwrapThrowExt;
use web_sys::{HtmlInputElement, HtmlSelectElement};
use yew::prelude::*;

use crate::components::plugin_curve;
use crate::error::{Error, ErrorSink, Message};
use crate::state::Plugin;
use crate::{Global, GlobalSamples};

/// How many steps a continuous parameter's slider has. Fine enough that a drag
/// feels smooth on a frequency control spanning three decades.
const STEPS: f64 = 1000.0;

pub(crate) enum Msg {
    SetGlobal(Global),
    SetSamples(GlobalSamples),
    SetWs(ws::Handle),
    OnResponse(Result<ws::RawPacket, ws::Error>),
    Select(PluginId),
    Add(PluginKind, Insertion),
    Remove(PluginId),
    Reorder(PluginId, i32),
    SetEnabled(PluginId, bool),
    SetInsertion(PluginId, Insertion),
    SetParam(PluginId, &'static ParamDesc, f32),
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    /// What the chains being edited belong to.
    pub(crate) host: ChainHost,
}

pub(crate) struct Plugins {
    global: Global,
    _global_handle: ContextHandle<Global>,
    samples: GlobalSamples,
    _samples_handle: ContextHandle<GlobalSamples>,
    ws: ws::Handle,
    _ws_handle: ContextHandle<ws::Handle>,
    errors: ErrorSink,
    _errors_handle: ContextHandle<ErrorSink>,
    /// Structural edits — add, remove, reorder, bypass.
    request: ws::Request,
    /// Parameter edits, kept apart so a knob drag never cancels a pending
    /// structural change (dropping a request cancels it).
    setting: ws::Request,
    /// Which slot's controls are on screen.
    selected: Option<PluginId>,
}

impl Component for Plugins {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetGlobal))
            .expect_throw("missing global");

        let (samples, _samples_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetSamples))
            .expect_throw("missing global samples");

        let (ws, _ws_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetWs))
            .expect_throw("missing ws");

        let (errors, _errors_handle) = ctx
            .link()
            .context::<ErrorSink>(Callback::noop())
            .expect_throw("missing error sink");

        Self {
            global,
            _global_handle,
            samples,
            _samples_handle,
            ws,
            _ws_handle,
            errors,
            _errors_handle,
            request: ws::Request::default(),
            setting: ws::Request::default(),
            selected: None,
        }
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        let host = ctx.props().host;

        match msg {
            Msg::SetGlobal(global) => {
                self.global = global;
                true
            }
            Msg::SetSamples(samples) => {
                self.samples = samples;
                true
            }
            Msg::SetWs(ws) => {
                self.ws = ws;
                true
            }
            Msg::OnResponse(response) => match self.try_update(Msg::OnResponse(response)) {
                Ok(()) => false,
                Err(error) => {
                    self.errors.emit(error);
                    false
                }
            },
            Msg::Select(plugin_id) => {
                self.selected = Some(plugin_id);
                true
            }
            Msg::Add(kind, insertion) => {
                self.request = self
                    .ws
                    .request()
                    .body(api::AddPluginRequest {
                        host,
                        kind,
                        insertion,
                    })
                    .on_raw_packet(ctx.link().callback(Msg::OnResponse))
                    .send();

                true
            }
            Msg::Remove(plugin_id) => {
                if self.selected == Some(plugin_id) {
                    self.selected = None;
                }

                self.request = self
                    .ws
                    .request()
                    .body(api::RemovePluginRequest { host, plugin_id })
                    .on_raw_packet(ctx.link().callback(Msg::OnResponse))
                    .send();

                true
            }
            Msg::Reorder(plugin_id, delta) => {
                self.request = self
                    .ws
                    .request()
                    .body(api::ReorderPluginRequest {
                        host,
                        plugin_id,
                        delta,
                    })
                    .on_raw_packet(ctx.link().callback(Msg::OnResponse))
                    .send();

                true
            }
            Msg::SetEnabled(plugin_id, enabled) => {
                self.request = self
                    .ws
                    .request()
                    .body(api::SetPluginEnabledRequest {
                        host,
                        plugin_id,
                        enabled,
                    })
                    .on_raw_packet(ctx.link().callback(Msg::OnResponse))
                    .send();

                true
            }
            Msg::SetInsertion(plugin_id, insertion) => {
                self.request = self
                    .ws
                    .request()
                    .body(api::SetPluginInsertionRequest {
                        host,
                        plugin_id,
                        insertion,
                    })
                    .on_raw_packet(ctx.link().callback(Msg::OnResponse))
                    .send();

                true
            }
            Msg::SetParam(plugin_id, param, value) => {
                self.setting = self
                    .ws
                    .request()
                    .body(api::SetPluginSettingRequest {
                        host,
                        plugin_id,
                        key: param.key,
                        value: param.encode(value),
                    })
                    .on_raw_packet(ctx.link().callback(Msg::OnResponse))
                    .send();

                true
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let host = ctx.props().host;
        let plugins = self.global.plugins().borrow();
        let chain = plugins.chain(host);

        // A chain that has lost the slot the panel was showing falls back to its
        // first, so the panel is never blank while there is something in it.
        let selected = self
            .selected
            .and_then(|id| chain.iter().find(|p| p.id == id))
            .or_else(|| chain.first());

        let section = |insertion: Insertion| {
            let slots = plugins
                .at(host, insertion)
                .map(|p| self.slot(ctx, p, selected));

            let add = |kind: PluginKind| {
                let onclick = ctx
                    .link()
                    .callback(move |_: MouseEvent| Msg::Add(kind, insertion));

                html! {
                    <button class="btn plugin-add" {onclick} title={format!("Add {}", kind.label())}>
                        {kind.label()}
                    </button>
                }
            };

            html! {
                <section class="plugin-section">
                    <h5 class="plugin-section-title">
                        {insertion.to_chain().label()}
                    </h5>
                    <ol class="plugin-slots">{ for slots }</ol>
                    <div class="plugin-adds">
                        { for PluginKind::ALL.iter().copied().map(add) }
                    </div>
                </section>
            }
        };

        html! {
            <div class="plugin-window">
                <div class="plugin-chains">
                    { section(Insertion::PreFader) }
                    { section(Insertion::PostFader) }
                </div>
                { match selected {
                    Some(plugin) => self.editor(ctx, plugin),
                    None => html! {
                        <div class="plugin-empty">{"No plugins on this channel yet."}</div>
                    },
                } }
            </div>
        }
    }
}

impl Plugins {
    fn try_update(&self, msg: Msg) -> Result<(), Error> {
        let Msg::OnResponse(response) = msg else {
            unreachable!("only response messages are fallible")
        };
        let packet = response.map_err(|error| Error::new(Message::UpdatingPlugins, error))?;
        let api::Empty = packet
            .decode()
            .map_err(|error| Error::new(Message::UpdatingPlugins, error))?;
        crate::e2e::trigger(&format!("{:?}", api::debug_id(packet.id())));
        Ok(())
    }
}

impl Plugins {
    /// One row in a chain: its name, whether it is engaged, and how to move it.
    fn slot(&self, ctx: &Context<Self>, plugin: &Plugin, selected: Option<&Plugin>) -> Html {
        let id = plugin.id;
        let link = ctx.link();

        let is_selected = selected.is_some_and(|s| s.id == id);
        let enabled = plugin.enabled;

        let class = match (is_selected, enabled) {
            (true, true) => "plugin-slot selected",
            (true, false) => "plugin-slot selected bypassed",
            (false, true) => "plugin-slot",
            (false, false) => "plugin-slot bypassed",
        };

        let onselect = link.callback(move |_: MouseEvent| Msg::Select(id));
        let ontoggle = link.callback(move |e: MouseEvent| {
            e.stop_propagation();
            Msg::SetEnabled(id, !enabled)
        });
        let onup = link.callback(move |e: MouseEvent| {
            e.stop_propagation();
            Msg::Reorder(id, -1)
        });
        let ondown = link.callback(move |e: MouseEvent| {
            e.stop_propagation();
            Msg::Reorder(id, 1)
        });
        let onremove = link.callback(move |e: MouseEvent| {
            e.stop_propagation();
            Msg::Remove(id)
        });

        html! {
            <li {class} onclick={onselect} data-test="plugin-slot">
                <button
                    class="plugin-power"
                    onclick={ontoggle}
                    title={if enabled { "Bypass" } else { "Engage" }}
                >
                    <span class="icon power" />
                </button>
                <span class="plugin-name">{plugin.kind.label()}</span>
                <button class="plugin-move" onclick={onup} title="Move earlier">
                    <span class="icon arrow-up" />
                </button>
                <button class="plugin-move" onclick={ondown} title="Move later">
                    <span class="icon arrow-down" />
                </button>
                <button class="plugin-remove" onclick={onremove} title="Remove">
                    <span class="icon trash" />
                </button>
            </li>
        }
    }

    /// The controls for one plugin, plus whatever it has to show for itself.
    fn editor(&self, ctx: &Context<Self>, plugin: &Plugin) -> Html {
        let id = plugin.id;
        let link = ctx.link();

        let (levels, rate) = {
            let borrow = self.samples.samples().borrow();
            (borrow.plugin(id), borrow.sample_rate())
        };

        // Until the graph has told us its rate, a coefficient cannot be
        // designed; the common default keeps the curve drawable and honest to
        // within the small shift a different rate would cause.
        let rate = if rate > 0 { rate as f32 } else { 48_000.0 };

        let controls = plugin
            .params()
            .iter()
            .map(|param| self.control(ctx, plugin, param));

        let insertion = plugin.insertion;
        let onmove = link.callback(move |_: MouseEvent| {
            let flipped = if insertion.is_post_fader() {
                Insertion::PreFader
            } else {
                Insertion::PostFader
            };

            Msg::SetInsertion(id, flipped)
        });

        html! {
            <div class="plugin-editor" data-test="plugin-editor">
                <header class="plugin-editor-head">
                    <h5>{plugin.kind.label()}</h5>
                    <button class="btn" onclick={onmove} title="Move to the other side of the fader">
                        {insertion.to_chain().label()}
                    </button>
                </header>
                { plugin_curve::visual(plugin, levels, rate, ctx.props().host) }
                <div class="plugin-params">{ for controls }</div>
            </div>
        }
    }

    /// One parameter's control, chosen by what the parameter means.
    fn control(&self, ctx: &Context<Self>, plugin: &Plugin, param: &'static ParamDesc) -> Html {
        let id = plugin.id;
        let link = ctx.link();
        let value = plugin.value(param);
        let onreset = link.callback(move |event: MouseEvent| {
            event.prevent_default();
            Msg::SetParam(id, param, param.default)
        });

        let body = match param.unit {
            Unit::Bool => {
                let checked = value >= 0.5;
                let onchange = link.callback(move |_: Event| {
                    Msg::SetParam(id, param, if checked { 0.0 } else { 1.0 })
                });

                html! {
                    <input type="checkbox" {checked} {onchange} />
                }
            }
            Unit::Choice(names) => {
                let onchange = link.callback(move |e: Event| {
                    let index = e
                        .target_dyn_into::<HtmlSelectElement>()
                        .map(|el| el.selected_index())
                        .unwrap_or(0)
                        .max(0) as f32;

                    Msg::SetParam(id, param, index)
                });

                let selected = value.round() as usize;

                let options = names.iter().enumerate().map(|(index, name)| {
                    html! { <option selected={index == selected}>{*name}</option> }
                });

                html! { <select {onchange}>{ for options }</select> }
            }
            _ => {
                let oninput = link.callback(move |e: InputEvent| {
                    let position = e
                        .target_dyn_into::<HtmlInputElement>()
                        .map(|el| el.value_as_number())
                        .unwrap_or(0.0);

                    Msg::SetParam(id, param, from_slider(param, position))
                });

                html! {
                    <input
                        type="range"
                        min="0"
                        max={STEPS.to_string()}
                        value={to_slider(param, value).to_string()}
                        {oninput}
                    />
                }
            }
        };

        html! {
            <label
                class="plugin-param"
                title={format!("{} — Double-click to reset", param.key)}
                ondblclick={onreset}
            >
                <span class="plugin-param-name">{label_of(param.key)}</span>
                {body}
                <span class="plugin-param-value">{format_value(param, value)}</span>
            </label>
        }
    }
}

/// The share of a deep gain slider's travel spent below [`dsp::DEEP_CUT_DB`].
///
/// Everything under that line is one gesture — taking the band, the output or
/// the makeup out of circuit entirely — so it needs enough travel to be
/// reachable and no more. The rest of the slider keeps the resolution it had
/// when the range stopped at -24 dB.
const DEEP_SHARE: f64 = 0.25;

/// Whether this parameter reaches so far below zero that a slider linear in
/// decibels would spend most of its travel on cuts nobody dials in by ear.
///
/// Only a *bipolar* gain qualifies. A threshold runs from silence up to zero and
/// is used across its whole span, so it stays linear — which is also how every
/// other compressor's threshold behaves.
fn is_deep_db(param: &ParamDesc) -> bool {
    matches!(param.unit, Unit::Db) && param.max > 0.0 && param.min < dsp::DEEP_CUT_DB
}

/// A parameter's value as a slider position.
///
/// Frequencies move logarithmically, because that is how they are heard and how
/// the analyzer they are drawn over lays them out. A gain that reaches down to
/// silence is split in two, so its deep tail cannot crowd out the region the
/// control is actually used in. Everything else is linear.
fn to_slider(param: &ParamDesc, value: f32) -> f64 {
    let (min, max, value) = (param.min as f64, param.max as f64, value as f64);

    let fraction = if matches!(param.unit, Unit::Hz) && min > 0.0 && max > min {
        (value.max(min) / min).ln() / (max / min).ln()
    } else if is_deep_db(param) {
        let deep = dsp::DEEP_CUT_DB as f64;

        if value <= deep {
            DEEP_SHARE * (value - min) / (deep - min)
        } else {
            DEEP_SHARE + (1.0 - DEEP_SHARE) * (value - deep) / (max - deep)
        }
    } else if max > min {
        (value - min) / (max - min)
    } else {
        0.0
    };

    (fraction.clamp(0.0, 1.0) * STEPS).round()
}

/// A slider position back to a parameter's value. The inverse of
/// [`to_slider`].
fn from_slider(param: &ParamDesc, position: f64) -> f32 {
    let (min, max) = (param.min as f64, param.max as f64);
    let fraction = (position / STEPS).clamp(0.0, 1.0);

    let value = if matches!(param.unit, Unit::Hz) && min > 0.0 && max > min {
        min * (max / min).powf(fraction)
    } else if is_deep_db(param) {
        let deep = dsp::DEEP_CUT_DB as f64;

        if fraction <= DEEP_SHARE {
            min + (deep - min) * fraction / DEEP_SHARE
        } else {
            deep + (max - deep) * (fraction - DEEP_SHARE) / (1.0 - DEEP_SHARE)
        }
    } else {
        min + (max - min) * fraction
    };

    value as f32
}

/// A parameter's value, as it should read on screen.
fn format_value(param: &ParamDesc, value: f32) -> String {
    match param.unit {
        Unit::Bool => if value >= 0.5 { "on" } else { "off" }.to_owned(),
        Unit::Choice(names) => names
            .get(value.round().max(0.0) as usize)
            .copied()
            .unwrap_or("—")
            .to_owned(),
        Unit::Hz if value >= 1000.0 => format!("{:.2} kHz", value / 1000.0),
        Unit::Hz => format!("{value:.0} Hz"),
        Unit::Ratio => format!("{value:.1}:1"),
        Unit::Ms if value < 10.0 => format!("{value:.1} ms"),
        Unit::Ms => format!("{value:.0} ms"),
        Unit::Q => format!("Q {value:.2}"),
        // At the bottom of a gain's travel the signal is gone rather than very
        // quiet, and reading it as a number invites the question of whether a
        // little more would remove it.
        Unit::Db if value <= dsp::SILENCE_DB => "-∞ dB".to_owned(),
        Unit::Db => format!("{value:.1} dB"),
    }
}

/// A readable name for a parameter key.
///
/// The keys are structured for storage — `band[0].gain` — and that structure is
/// exactly what makes a good label once the punctuation is turned back into
/// words.
fn label_of(key: &str) -> String {
    let mut out = String::with_capacity(key.len() + 4);

    for part in key.split('.') {
        if !out.is_empty() {
            out.push(' ');
        }

        for ch in part.chars() {
            match ch {
                '_' => out.push(' '),
                '[' => out.push(' '),
                ']' => {}
                ch => out.push(ch),
            }
        }
    }

    // Only the first letter is capitalized: these read as phrases, not titles.
    let mut chars = out.chars();

    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => out,
    }
}

#[cfg(test)]
mod tests {
    use api::PluginKind;
    use dsp::{ParamDesc, compressor, descriptor, eq};

    use super::{DEEP_SHARE, STEPS, format_value, from_slider, is_deep_db, to_slider};

    fn param(kind: PluginKind, index: usize) -> &'static ParamDesc {
        &descriptor(kind).params[index]
    }

    #[test]
    fn a_slider_position_survives_the_round_trip() {
        for &kind in PluginKind::ALL {
            for p in descriptor(kind).params {
                if p.unit.is_discrete() {
                    continue;
                }

                for step in 0..=STEPS as u32 {
                    let position = f64::from(step);
                    let value = from_slider(p, position);
                    assert_eq!(
                        to_slider(p, value),
                        position,
                        "{} at {position} became {value}",
                        p.key
                    );
                }
            }
        }
    }

    #[test]
    fn only_a_bipolar_gain_that_reaches_silence_is_tapered() {
        // A threshold runs from silence up to zero and is dialled across its
        // whole span, so it stays linear like every other console's.
        assert!(is_deep_db(param(PluginKind::Eq, eq::OUTPUT_GAIN)));
        assert!(is_deep_db(param(
            PluginKind::Eq,
            eq::band(0, eq::BAND_GAIN)
        )));
        assert!(!is_deep_db(param(
            PluginKind::Compressor,
            compressor::THRESHOLD
        )));
        assert!(!is_deep_db(param(PluginKind::Compressor, compressor::KNEE)));
        assert!(!is_deep_db(param(
            PluginKind::Compressor,
            compressor::RATIO
        )));
    }

    #[test]
    fn a_tapered_gain_keeps_its_useful_region_at_full_resolution() {
        let p = param(PluginKind::Eq, eq::band(0, eq::BAND_GAIN));

        // Unity sits where the deep tail leaves off plus its share of what
        // remains, not at 120/144 of the travel.
        assert_eq!(to_slider(p, dsp::DEEP_CUT_DB), DEEP_SHARE * STEPS);
        assert_eq!(from_slider(p, 0.0), p.min);
        assert_eq!(from_slider(p, STEPS), p.max);

        // A decibel either side of unity is still a distinct position, which is
        // the whole point of not spending the slider on the tail.
        assert_ne!(to_slider(p, 0.0), to_slider(p, 1.0));
        assert_ne!(to_slider(p, 0.0), to_slider(p, -1.0));
    }

    #[test]
    fn the_bottom_of_a_gain_reads_as_silence() {
        let p = param(PluginKind::Eq, eq::OUTPUT_GAIN);
        assert_eq!(format_value(p, p.min), "-∞ dB");
        assert_eq!(format_value(p, 0.0), "0.0 dB");
    }
}
