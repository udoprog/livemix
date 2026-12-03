//! One plugin's own editor: its parameters and whatever it has to show for
//! itself. The chain rail that puts a plugin here lives on the strip itself.

use api::{
    ChainHost, Direction, Insertion, PluginId, PluginKey, PluginKind, RawTarget, SampleTarget,
    Style,
};
use dsp::{
    ParamDesc, Setting, Unit, chorus, eq, expander, generator, pitch, position, synth, voice,
};
use sockel::{Align, ClusterProps, Gap, Justify, stack};
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use web_sys::{Document, Element};
use yew::prelude::*;

use crate::class;
use crate::components::eq::{self as eq_ui, EqPlot, Move, NewBand, Resonate, Section};
use crate::components::{
    BarHost, Channel, Choice, ControlAddress, InlineToggle, LinkToggle, PluginOutsWatch,
    RelatedItem, RelatedToolbar, SampleSource, Select, Slider, TapSelect, TextInput, Toggle,
    ValueField, channel_side, form, plugin_curve, plugin_plot,
};
use crate::ctx::link_ctx;
use crate::l10n::{Phrases, args};
use crate::param::{STEPS, format_value, from_slider, label_of, parse_setting, to_slider};
use crate::state::Plugin;
use crate::state::{Change, Listener};
use crate::ui::{Help, OpenWindows, RoutingFilter, WindowKind};
use crate::wheel::Notch;
use crate::{Global, GlobalSamples};

/// One notch of the wheel on a continuous parameter. The same notch a fader
/// takes over the same thousand steps, so the gesture goes the same distance
/// wherever on the surface it is made.
const NOTCH: Notch = Notch::new(5);

/// One notch on a count, which counts whole things and so steps by one of them.
const COUNT_NOTCH: Notch = Notch::new(1);

/// **What the voice changer's one `amount` control is called**, which is a
/// different word per voice: there is only ever one thing about a voice worth
/// reaching for, and what that thing *is* changes. The descriptor says what a
/// voice is; what to call its control is the browser's to decide, which is also
/// what keeps these keys where `tools check-l10n` can see them.
fn voice_amount(selected: usize) -> &'static str {
    match selected {
        voice::CHIPMUNK | voice::GIANT | voice::DEMON => "fx-voice-shift",
        voice::ROBOT => "fx-voice-carrier",
        voice::RADIO => "fx-voice-drive",
        voice::UNDERWATER | voice::ALIEN => "fx-voice-sweep",
        _ => "fx-voice-amount",
    }
}

fn selected_band_for_delete(key: &str, section: Section) -> Option<usize> {
    (key == "Delete")
        .then_some(section)
        .and_then(|section| match section {
            Section::Band(index) => Some(index),
            Section::HighPass | Section::LowPass => None,
        })
}

/// Whether a key press was typed into something, in which case it is text
/// rather than a shortcut and nothing here may act on it.
use crate::ui::is_typing;

fn document() -> Option<Document> {
    web_sys::window()?.document()
}

/// The document-level listeners an editor keeps for as long as it is on screen.
struct Listeners {
    keydown: Closure<dyn FnMut(KeyboardEvent)>,
    pointerdown: Closure<dyn FnMut(PointerEvent)>,
}

pub(crate) enum Msg {
    Changed,
    SetL10n(Phrases),
    SetSamples(GlobalSamples),
    SetParam(PluginId, &'static ParamDesc, Setting),
    SetKeyTap(PluginId, Insertion),
    SetKeyPlugin(PluginId, u8, Option<(PluginId, Option<u8>)>),
    SetName(PluginId, String),
    SetWidth(PluginId, api::PluginWidth),
    ToggleChainPort(PluginId, Direction, u8),
    ToggleChainChannel(PluginId, Direction, u8, usize, usize),
    ShowPortRoutes(PluginId, Direction),
    SelectSection(Section),
    ToggleSection(PluginId, Section),
    MoveSection(PluginId, Move),
    ResonateSection(PluginId, Resonate),
    AddBand(PluginId, Option<NewBand>),
    RemoveBand(PluginId, usize),
    PressedAnywhere(Option<Element>),
    KeyAnywhere(KeyboardEvent),
    SetOpenWindows(OpenWindows),
}

/// What a parameter's row carries beyond the parameter itself.
#[derive(Default)]
struct Extra {
    beside: Option<Html>,
    taken: Option<f32>,
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    pub(crate) host: ChainHost,
    pub(crate) focus: PluginId,
    #[prop_or_default]
    pub(crate) section: Option<Section>,
    #[prop_or_default]
    pub(crate) onsection: Callback<Option<Section>>,
    #[prop_or_default]
    pub(crate) menus: BarHost,
}

pub(crate) struct Plugins {
    global: Global,
    _global_handle: Option<ContextHandle<Global>>,
    _plugins: Listener<Change<ChainHost>>,
    l10n: Phrases,
    _l10n_handle: Option<ContextHandle<Phrases>>,
    samples: GlobalSamples,
    _samples_handle: Option<ContextHandle<GlobalSamples>>,
    selected: PluginId,
    windows: OpenWindows,
    _windows_handle: Option<ContextHandle<OpenWindows>>,
    section: Section,
    root: NodeRef,
    active: bool,
    listeners: Option<Listeners>,
    rate: u32,
}

impl Component for Plugins {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = link_ctx::<Self, Global>(ctx.link(), Callback::noop());

        let _plugins = global.on_plugins(ctx.link().callback(|_| Msg::Changed));

        let (l10n, _l10n_handle) = link_ctx(ctx.link(), ctx.link().callback(Msg::SetL10n));

        let (samples, _samples_handle) = link_ctx(ctx.link(), ctx.link().callback(Msg::SetSamples));

        let (windows, _windows_handle) =
            link_ctx(ctx.link(), ctx.link().callback(Msg::SetOpenWindows));

        let rate = samples.samples().borrow().sample_rate();

        Self {
            global,
            _global_handle,
            _plugins,
            l10n,
            _l10n_handle,
            samples,
            _samples_handle,
            selected: ctx.props().focus,
            windows,
            _windows_handle,
            section: ctx.props().section.unwrap_or(Section::HighPass),
            root: NodeRef::default(),
            active: false,
            listeners: None,
            rate,
        }
    }

    fn changed(&mut self, ctx: &Context<Self>, old: &Self::Properties) -> bool {
        if ctx.props().focus != old.focus {
            if self.selected != ctx.props().focus {
                self.set_section(ctx, ctx.props().section.unwrap_or(Section::HighPass));
            }

            self.selected = ctx.props().focus;
        }

        if ctx.props().section != old.section
            && let Some(section) = ctx.props().section
        {
            self.section = section;
        }

        true
    }

    fn rendered(&mut self, ctx: &Context<Self>, first_render: bool) {
        if !first_render {
            return;
        }

        let Some(document) = document() else {
            return;
        };

        let link = ctx.link().clone();
        let keydown = Closure::<dyn FnMut(KeyboardEvent)>::new(move |event: KeyboardEvent| {
            link.send_message(Msg::KeyAnywhere(event));
        });

        let link = ctx.link().clone();
        let pointerdown = Closure::<dyn FnMut(PointerEvent)>::new(move |event: PointerEvent| {
            let target = event.target().and_then(|t| t.dyn_into::<Element>().ok());
            link.send_message(Msg::PressedAnywhere(target));
        });

        _ = document.add_event_listener_with_callback("keydown", keydown.as_ref().unchecked_ref());

        _ = document.add_event_listener_with_callback_and_bool(
            "pointerdown",
            pointerdown.as_ref().unchecked_ref(),
            true,
        );

        self.listeners = Some(Listeners {
            keydown,
            pointerdown,
        });
    }

    fn destroy(&mut self, _: &Context<Self>) {
        let (Some(listeners), Some(document)) = (self.listeners.take(), document()) else {
            return;
        };

        _ = document.remove_event_listener_with_callback(
            "keydown",
            listeners.keydown.as_ref().unchecked_ref(),
        );
        _ = document.remove_event_listener_with_callback_and_bool(
            "pointerdown",
            listeners.pointerdown.as_ref().unchecked_ref(),
            true,
        );
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        let host = ctx.props().host;

        match msg {
            Msg::Changed => true,
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
            Msg::SetSamples(samples) => {
                self.samples = samples;

                let rate = self.samples.samples().borrow().sample_rate();
                let moved = rate != self.rate;
                self.rate = rate;
                moved
            }
            Msg::SetOpenWindows(windows) => {
                self.windows = windows;
                false
            }
            Msg::SetParam(plugin_id, param, value) => {
                self.set_param(ctx, plugin_id, param, value);
                true
            }
            Msg::SetKeyTap(plugin_id, insertion) => {
                let Some(plugin) = self.plugin(host, plugin_id) else {
                    return false;
                };

                let current = plugin.key(dsp::INPUT_KEY).unwrap_or_default();

                let key = PluginKey::new(
                    dsp::INPUT_KEY as u8,
                    current.port,
                    insertion,
                    current.channels,
                );

                self.global.set_plugin_key(host, plugin_id, key);
                true
            }
            Msg::SetKeyPlugin(plugin_id, input, source) => {
                let Some(plugin) = self.plugin(host, plugin_id) else {
                    return false;
                };

                let current = plugin.key(usize::from(input)).unwrap_or_default();

                let key = match source {
                    Some((source, Some(output))) => {
                        PluginKey::from_output(input, source, output, current.channels)
                    }
                    Some((source, None)) => PluginKey::from_plugin(input, source, current.channels),
                    None if current.source_plugin().is_some() => PluginKey::default(),
                    None => return false,
                };

                let key = PluginKey { input, ..key };

                self.global.set_plugin_key(host, plugin_id, key);
                true
            }
            Msg::ToggleChainPort(plugin_id, side, index) => {
                let Some(plugin) = self.plugin(host, plugin_id) else {
                    return false;
                };

                let joined = plugin.ports.joined(side, usize::from(index));

                self.global
                    .set_plugin_chain_port(host, plugin_id, side, index, !joined);
                true
            }
            Msg::SetName(plugin_id, name) => {
                self.global.set_plugin_name(host, plugin_id, &name);
                true
            }
            Msg::SetWidth(plugin_id, width) => {
                self.global.set_plugin_width(host, plugin_id, width);
                true
            }
            Msg::ToggleChainChannel(plugin_id, side, index, from, to) => {
                let Some(plugin) = self.plugin(host, plugin_id) else {
                    return false;
                };

                let widths = self.chain_widths(host, &plugin, side);

                let map = plugin
                    .ports
                    .channels(side, usize::from(index))
                    .resolve(widths.0, widths.1)
                    .toggled(Some(from), Some(to), widths);

                self.global
                    .set_plugin_chain_channels(host, plugin_id, side, index, map);
                true
            }
            Msg::ShowPortRoutes(plugin_id, side) => {
                self.windows
                    .show_routing(RoutingFilter::effect_port(host, plugin_id, side));
                false
            }
            Msg::SelectSection(section) => {
                self.set_section(ctx, section);
                self.active = true;
                true
            }
            Msg::ToggleSection(plugin_id, section) => {
                let Some(plugin) = self.plugin(host, plugin_id) else {
                    return false;
                };

                let param = eq_ui::param(section.enabled());
                let engaged = Setting::Bool(!plugin.flag(section.enabled()));
                self.set_param(ctx, plugin_id, param, engaged);
                true
            }
            Msg::MoveSection(plugin_id, moved) => {
                let freq = eq_ui::param(moved.section.freq());
                self.set_param(ctx, plugin_id, freq, Setting::Real(moved.freq));

                if let (Some(index), Some(gain)) = (moved.section.gain(), moved.gain) {
                    let param = eq_ui::param(index);
                    self.set_param(ctx, plugin_id, param, Setting::Real(gain));
                }

                true
            }
            Msg::ResonateSection(plugin_id, resonated) => {
                let q = eq_ui::param(resonated.section.q());
                self.set_param(ctx, plugin_id, q, Setting::Real(resonated.q));
                true
            }
            Msg::AddBand(plugin_id, position) => {
                let Some(plugin) = self.plugin(host, plugin_id) else {
                    return false;
                };

                let count = plugin.bands();

                if count >= eq::MAX_BANDS {
                    return false;
                }

                for field in [eq::BAND_TYPE, eq::BAND_FREQ, eq::BAND_GAIN, eq::BAND_Q] {
                    let param = eq_ui::param(eq::band(count, field));
                    let value = match (field, position) {
                        (eq::BAND_FREQ, Some(position)) => Setting::Real(position.freq),
                        (eq::BAND_GAIN, Some(position)) => Setting::Real(position.gain),
                        _ => param.default_setting(),
                    };
                    self.set_param(ctx, plugin_id, param, value);
                }

                let enabled = eq_ui::param(eq::band(count, eq::BAND_ENABLED));
                self.set_param(ctx, plugin_id, enabled, Setting::Bool(true));

                let bands = eq_ui::param(eq::BAND_COUNT);
                self.set_param(ctx, plugin_id, bands, Setting::Int(count as i64 + 1));

                self.set_section(ctx, Section::Band(count));
                true
            }
            Msg::RemoveBand(plugin_id, index) => self.remove_band(ctx, plugin_id, index),
            Msg::PressedAnywhere(target) => {
                self.active = match (target, self.root.cast::<Element>()) {
                    (Some(target), Some(root)) => root.contains(Some(&target)),
                    _ => false,
                };

                false
            }
            Msg::KeyAnywhere(event) => {
                if !self.active || is_typing(event.target()) {
                    return false;
                }

                let Some(plugin) = self.editing(ctx, host) else {
                    return false;
                };

                if plugin.kind != PluginKind::Eq {
                    return false;
                }

                let Some(index) = selected_band_for_delete(&event.key(), self.section_of(&plugin))
                else {
                    return false;
                };

                event.prevent_default();
                self.remove_band(ctx, plugin.id, index)
            }
        }
    }

    /// The window is a grid of one column; the toolbar row only exists when
    /// [`RelatedToolbar`] draws a band of its own, so an empty toolbar or one
    /// portalled into the window's chrome does not leave the editor stretched
    /// into a row meant for a row above it.
    fn view(&self, ctx: &Context<Self>) -> Html {
        let host = ctx.props().host;
        let selected = self.editing(ctx, host);
        let related = selected
            .as_ref()
            .map(|plugin| self.related(host, plugin.id))
            .unwrap_or_default();
        let menus = ctx.props().menus.clone();
        let has_related = !related.is_empty() && matches!(menus, BarHost::Own);

        html! {
            <div
                class={classes!(class::PLUGIN_WINDOW, has_related.then_some(class::PLUGIN_WINDOW_RELATED))}
                ref={self.root.clone()}
            >
                { match selected.as_ref() {
                    Some(plugin) => html! {
                        <>
                            <RelatedToolbar
                                label={self.l10n.text("config-related-label")}
                                host={menus}
                                items={related}
                            />
                            {self.editor(ctx, plugin)}
                        </>
                    },
                    None => html! {
                        <div class={class::EMPTY_PAGE}>{self.l10n.text("fx-gone")}</div>
                    },
                } }
            </div>
        }
    }
}

impl Plugins {
    /// What is related to the plugin being edited: where it is wired, and
    /// what is actually stored for it.
    fn related(&self, host: ChainHost, plugin_id: PluginId) -> Vec<RelatedItem> {
        let windows = self.windows.clone();
        let routing = WindowKind::Routing(RoutingFilter::effect(host, plugin_id));
        let raw = WindowKind::Raw(RawTarget::Plugin {
            host,
            id: plugin_id,
        });

        vec![
            RelatedItem {
                test: "plugin-related-routes",
                icon: routing.icon(),
                tooltip: self.l10n.text("window-routing-open").into(),
                onpress: {
                    let windows = windows.clone();
                    Callback::from(move |_: MouseEvent| windows.show(routing))
                },
                ..Default::default()
            },
            RelatedItem {
                test: "plugin-related-raw",
                icon: raw.icon(),
                tooltip: self.l10n.text("window-raw-open").into(),
                onpress: Callback::from(move |_: MouseEvent| windows.show(raw)),
                ..Default::default()
            },
        ]
    }
}

impl Plugins {
    /// One plugin of a host's chain, as the server last described it.
    fn plugin(&self, host: ChainHost, plugin_id: PluginId) -> Option<Plugin> {
        self.global
            .plugins()
            .borrow()
            .chain(host)
            .iter()
            .find(|p| p.id == plugin_id)
            .cloned()
    }

    /// The plugin whose controls are on screen.
    fn editing(&self, ctx: &Context<Self>, host: ChainHost) -> Option<Plugin> {
        self.global
            .plugins()
            .borrow()
            .chain(host)
            .iter()
            .find(|p| p.id == ctx.props().focus)
            .cloned()
    }

    /// Take one band out of an equalizer.
    fn remove_band(&mut self, ctx: &Context<Self>, plugin_id: PluginId, index: usize) -> bool {
        let host = ctx.props().host;

        let Some(plugin) = self.plugin(host, plugin_id) else {
            return false;
        };

        let count = plugin.bands();

        if index >= count {
            return false;
        }

        let last = count - 1;

        if index != last {
            for field in 0..eq::BAND_STRIDE {
                let from = eq_ui::param(eq::band(last, field));
                let into = eq_ui::param(eq::band(index, field));
                self.set_param(ctx, plugin_id, into, plugin.setting(from));
            }
        }

        let bands = eq_ui::param(eq::BAND_COUNT);
        self.set_param(ctx, plugin_id, bands, Setting::Int(last as i64));
        true
    }

    /// Send one parameter edit.
    fn set_param(
        &mut self,
        ctx: &Context<Self>,
        plugin_id: PluginId,
        param: &'static ParamDesc,
        value: Setting,
    ) {
        let host = ctx.props().host;

        if let Some(plugin) = self.plugin(host, plugin_id)
            && let Some(follows) = position_follows(&plugin, param, value)
        {
            for (index, value) in follows {
                if let Some(param) = plugin.params().get(index) {
                    self.global
                        .set_plugin_setting(host, plugin_id, param.key, param.encode(value));
                }
            }
        }

        self.global
            .set_plugin_setting(host, plugin_id, param.key, param.encode_setting(value));
    }
}

/// **What else a positioner's edit writes, so its two modes keep describing
/// one place**: a switch of mode writes the new mode's settings from where the
/// source is, and an edit in one mode writes the other's to match. Whichever
/// order they arrive in, the mode being heard is already right.
fn position_follows(
    plugin: &Plugin,
    param: &'static ParamDesc,
    value: Setting,
) -> Option<[(usize, f32); 3]> {
    if plugin.kind != PluginKind::Position {
        return None;
    }

    let index = plugin.params().iter().position(|p| p.key == param.key)?;
    let mode = plugin.count_at(position::MODE);
    let new = param.decode(&param.encode_setting(value));

    if index == position::MODE {
        let wanted = new.round() as i64;

        if wanted == mode {
            return None;
        }

        let place = position::place(mode, |at| plugin.at(at));
        return Some(position::describe(wanted, &place));
    }

    if !position::reads(mode, index) {
        return None;
    }

    let place = position::place(mode, |at| if at == index { new } else { plugin.at(at) });
    Some(position::describe(position::other(mode), &place))
}

impl Plugins {
    /// The controls for one plugin, plus whatever it has to show for itself.
    fn editor(&self, ctx: &Context<Self>, plugin: &Plugin) -> Html {
        let rate = if self.rate > 0 {
            self.rate as f32
        } else {
            48_000.0
        };

        let body = match plugin.kind {
            PluginKind::Eq => self.equalizer(ctx, plugin, rate),
            PluginKind::Compressor | PluginKind::Expander => {
                // The gate moves out of the list and up beside the ratio it
                // takes over, and while it is pressed the knee goes with it:
                // `dsp::expander_out_db` reads a knee as zero at an infinite
                // ratio, so a control left on screen would be one that does
                // nothing.
                let gated = matches!(plugin.kind, PluginKind::Expander)
                    .then(|| plugin.flag(expander::GATE));

                let controls = plugin
                    .params()
                    .iter()
                    .enumerate()
                    .filter(move |(index, _)| match (gated, *index) {
                        (Some(_), expander::GATE) => false,
                        (Some(on), expander::KNEE) => !on,
                        _ => true,
                    })
                    .map(|(index, param)| {
                        let extra = match gated {
                            Some(on) if index == expander::RATIO => Extra {
                                beside: Some(self.gate(ctx, plugin, on)),
                                taken: on.then_some(dsp::INFINITE_RATIO),
                            },
                            _ => Extra::default(),
                        };

                        self.control_with(ctx, plugin, param, label_of(param.key), extra)
                    });

                html! {
                    <>{ for controls }</>
                }
            }
            PluginKind::DeEsser
            | PluginKind::Reverb
            | PluginKind::Limiter
            | PluginKind::Align
            | PluginKind::Delay
            | PluginKind::Phaser
            | PluginKind::Saturation
            | PluginKind::StereoWidth
            | PluginKind::Transient
            | PluginKind::Amplifier => {
                let controls = plugin
                    .params()
                    .iter()
                    .map(|param| self.control(ctx, plugin, param, label_of(param.key)));

                html! {
                    <>{ for controls }</>
                }
            }
            PluginKind::Chorus => {
                // Only a flanger feeds its copy back, so a chorus is offered
                // no feedback control to turn without hearing it.
                let feeds_back =
                    chorus::feeds_back(plugin.count_at(chorus::EFFECT).max(0) as usize);

                let controls = plugin
                    .params()
                    .iter()
                    .enumerate()
                    .filter(move |(index, _)| *index != chorus::FEEDBACK || feeds_back)
                    .map(|(_, param)| self.control(ctx, plugin, param, label_of(param.key)));

                html! {
                    <>{ for controls }</>
                }
            }
            PluginKind::Voice => {
                let voice = plugin.count_at(voice::VOICE).max(0) as usize;
                let amount = self.l10n.text(voice_amount(voice));

                let controls = plugin.params().iter().enumerate().map(|(index, param)| {
                    let label = match index {
                        voice::AMOUNT => amount.to_string(),
                        _ => label_of(param.key),
                    };

                    self.control(ctx, plugin, param, label)
                });

                html! {
                    <>{ for controls }</>
                }
            }
            PluginKind::Position => {
                let mode = plugin.count_at(position::MODE);

                let controls = plugin
                    .params()
                    .iter()
                    .enumerate()
                    .filter(move |(index, _)| position::reads(mode, *index))
                    .map(|(_, param)| self.control(ctx, plugin, param, label_of(param.key)));

                html! {
                    <>{ for controls }</>
                }
            }
            PluginKind::Pitch => {
                // Three modes over one output, asking two different questions:
                // an interval, spelled either way, or a shift in hertz. The
                // shifter offers whichever controls the mode reads and never all
                // of them.
                let interval = plugin.count_at(pitch::MODE).max(0) as usize == pitch::TWELVE_TET;

                let controls = plugin
                    .params()
                    .iter()
                    .enumerate()
                    .filter(move |(index, _)| match *index {
                        pitch::NOTES | pitch::CENTS => interval,
                        pitch::SHIFT => !interval,
                        _ => true,
                    })
                    .map(|(_, param)| self.control(ctx, plugin, param, label_of(param.key)));

                html! {
                    <>{ for controls }</>
                }
            }
            PluginKind::Synth => {
                // A voice made of noise has no pitch, so nothing that moves a
                // pitch is offered for one -- the same question the generator
                // next door asks of the same table of waveforms.
                let tonal = generator::is_tonal(plugin.count_at(synth::WAVEFORM).max(0) as usize);

                let controls = plugin
                    .params()
                    .iter()
                    .enumerate()
                    .filter(move |(index, _)| match *index {
                        synth::OCTAVE | synth::DETUNE | synth::GLIDE => tonal,
                        _ => true,
                    })
                    .map(|(_, param)| self.control(ctx, plugin, param, label_of(param.key)));

                html! {
                    <>{ for controls }</>
                }
            }
            PluginKind::Generator => {
                let waveform = plugin.count_at(generator::WAVEFORM).max(0) as usize;
                let tonal = generator::is_tonal(waveform);

                let controls = plugin
                    .params()
                    .iter()
                    .enumerate()
                    .filter(move |(index, _)| match *index {
                        generator::FREQ => tonal,
                        generator::STEREO_MODE => !tonal,
                        _ => true,
                    })
                    .map(|(_, param)| self.control(ctx, plugin, param, label_of(param.key)));

                html! {
                    <>{ for controls }</>
                }
            }
        };

        let heading = form::heading(&self.l10n, "fx-parameters", None);

        let plot = match plugin.kind {
            PluginKind::Compressor
            | PluginKind::Expander
            | PluginKind::DeEsser
            | PluginKind::Limiter => Some(plugin_curve::transfer(ctx.props().host, plugin)),
            _ => plugin_plot::plot(plugin),
        };

        let plot = plot.map(|plot| html! { <div class={class::FORM_WIDE}>{plot}</div> });

        html! {
            <div class={classes!(stack(Gap::Tight), class::PLUGIN_EDITOR)} data-test="plugin-editor">
                <div class={form::measured()}>
                    {self.enabled_row(ctx, plugin)}
                    {self.name_row(ctx, plugin)}
                    {heading}
                    {plot}
                    {body}
                    {self.routing_panel(ctx, plugin)}
                </div>
            </div>
        }
    }

    /// **Whether this effect is working or bypassed**, the one switch every
    /// effect has. The row carries the effect's own address, so a right-click
    /// on it puts the switch on a surface or learns it from MIDI.
    fn enabled_row(&self, ctx: &Context<Self>, plugin: &Plugin) -> Html {
        let host = ctx.props().host;
        let id = plugin.id;
        let global = self.global.clone();

        let address = ControlAddress::Plugin {
            host,
            plugin: id,
            control: api::PluginControl::Enabled,
        };

        let onchange = Callback::from(move |on: bool| global.set_plugin_enabled(host, id, on));

        html! {
            <div
                class={classes!(class::FORM_FIELD, class::SWITCH)}
                data-test="plugin-enabled-row"
                data-control={address.to_string()}
            >
                <label class={class::FORM_LABEL}>{self.l10n.text("control-effect-enabled")}</label>
                <sockel::Switch
                    on={plugin.enabled}
                    testid="plugin-enabled"
                    label={self.l10n.text("control-effect-enabled-hint")}
                    on_change={onchange}
                />
            </div>
        }
    }

    /// **What this one is called.** Two compressors on a strip are the same
    /// three letters twice until somebody says which is which, so the name is
    /// typed here and worn by the slot on the mixer strip.
    fn name_row(&self, ctx: &Context<Self>, plugin: &Plugin) -> Html {
        let id = plugin.id;
        let link = ctx.link();

        html! {
            <div class={class::FORM_FIELD}>
                <label class={class::FORM_LABEL}>{self.l10n.text("fx-name")}</label>
                <TextInput
                    value={plugin.name.clone()}
                    placeholder={self.l10n.text(plugin.kind.label())}
                    title={self.l10n.text("fx-name-hint")}
                    test="plugin-name"
                    onchange={link.callback(move |name: String| Msg::SetName(id, name))}
                    onreset={link.callback(move |()| Msg::SetName(id, String::new()))} />
            </div>
        }
    }

    /// **Everything about where this plugin's signal comes from and goes**: how
    /// wide it runs, every port it has, and how each stands. An input or an
    /// output joined to the chain is fed by it or carries it on -- and where
    /// more than one output is joined, they sum -- while a port taken off the
    /// chain is wired from the routing window, which is what a press on the port
    /// itself opens.
    fn routing_panel(&self, ctx: &Context<Self>, plugin: &Plugin) -> Html {
        let sides = [Direction::Input, Direction::Output]
            .into_iter()
            .map(|side| self.side_panel(ctx, plugin, side));

        let heading = form::heading_with_test(
            &self.l10n,
            "fx-routing",
            "plugin-routing",
            Some(html! { <Help text={self.l10n.text("fx-routing-hint")} /> }),
        );

        html! {
            <>
                {heading}
                {self.width_row(ctx, plugin)}
                {self.width_fold(ctx, plugin)}
                { for sides }
                <PluginOutsWatch host={ctx.props().host} plugin={plugin.id} />
            </>
        }
    }

    /// **How many channels the plugin runs.** Left alone it follows the strip,
    /// which is what a plugin dropped on a mono channel and on a stereo one
    /// should each do without being told; given a count it keeps that count and
    /// the maps below say how the strip reaches it.
    fn width_row(&self, ctx: &Context<Self>, plugin: &Plugin) -> Html {
        let id = plugin.id;
        let link = ctx.link();
        let host = self.chain_width(ctx.props().host);

        let follow = AttrValue::from(
            self.l10n
                .msg("fx-width-follow", &args([("channels", host.to_string())])),
        );

        let options = core::iter::once(Choice::new(0, follow))
            .chain((1..=api::MAX_CHANNELS).map(|count| {
                let key = match count {
                    1 => "fx-width-mono",
                    _ => "fx-width-stereo",
                };

                Choice::new(count, self.l10n.text(key))
            }))
            .collect::<Vec<_>>();

        html! {
            <div class={class::FORM_FIELD} data-test="plugin-width">
                <label class={class::FORM_LABEL} title={self.l10n.text("fx-width-hint")}>
                    {self.l10n.text("fx-width")}
                </label>
                <Select<usize>
                    current={plugin.width.to_stored() as usize}
                    options={options}
                    menu_headed=false
                    prompt={self.l10n.text("fx-width")}
                    help={self.l10n.text("fx-width-hint")}
                    test="plugin-width-select"
                    onchange={link.callback(move |count: usize| {
                        Msg::SetWidth(id, api::PluginWidth::from_stored(count as i64))
                    })} />
            </div>
        }
    }

    /// **What crossing between the strip's width and the plugin's does**, shown
    /// only when they differ: a narrower plugin is fed the strip summed and
    /// spread back, a wider one the reverse.
    fn width_fold(&self, ctx: &Context<Self>, plugin: &Plugin) -> Html {
        let strip = self.chain_width(ctx.props().host);
        let effect = plugin.width.resolve(strip);

        let key = match effect.cmp(&strip) {
            core::cmp::Ordering::Less => "fx-width-sums",
            core::cmp::Ordering::Greater => "fx-width-spreads",
            core::cmp::Ordering::Equal => return Html::default(),
        };

        let text = self
            .l10n
            .msg(key, &args([("strip", strip), ("effect", effect)]));

        html! {
            <p class={class::FORM_HINT} data-test="plugin-width-fold" data-fold={key}>
                {text}
            </p>
        }
    }

    /// How wide the strip hosting this chain is, which is what the chain
    /// carries.
    fn chain_width(&self, host: ChainHost) -> usize {
        match host {
            ChainHost::Port { id } => self
                .global
                .ports()
                .borrow()
                .get(&id)
                .map(|p| p.kind.channels()),
            ChainHost::Bus { id } => self
                .global
                .buses()
                .borrow()
                .get(&id)
                .map(|b| b.kind.channels()),
        }
        .unwrap_or(1)
    }

    /// The two widths one of a plugin's chain connections runs between: the
    /// chain into the plugin on an input, the plugin into the chain on an
    /// output.
    fn chain_widths(&self, host: ChainHost, plugin: &Plugin, side: Direction) -> (usize, usize) {
        let chain = self.chain_width(host);
        let width = plugin.width.resolve(chain);

        match side {
            Direction::Input => (chain, width),
            Direction::Output => (width, chain),
        }
    }

    /// One side of the plugin: a row per port it declares there.
    fn side_panel(&self, ctx: &Context<Self>, plugin: &Plugin, side: Direction) -> Html {
        let count = plugin.port_count(side);

        if count == 0 {
            return Html::default();
        }

        let (name, hint) = match side {
            Direction::Input => ("fx-ins", "fx-ins-hint"),
            Direction::Output => ("fx-outs", "fx-outs-hint"),
        };

        let rows = (0..count).map(|index| self.port_row(ctx, plugin, side, index));

        let heading = form::heading(
            &self.l10n,
            name,
            Some(html! { <Help text={self.l10n.text(hint)} /> }),
        );

        html! {
            <>
                {heading}
                { for rows }
            </>
        }
    }

    /// One port of the plugin: what it is called, whether the chain runs
    /// through it, and everything standing on it.
    fn port_row(
        &self,
        ctx: &Context<Self>,
        plugin: &Plugin,
        side: Direction,
        index: usize,
    ) -> Html {
        let host = ctx.props().host;
        let id = plugin.id;
        let link = ctx.link();

        let Some(name) = plugin.port_name(side, index) else {
            return Html::default();
        };

        let style = match host {
            ChainHost::Port { id } => self.global.ports().borrow().get(&id).map(|p| p.style),
            ChainHost::Bus { id } => self.global.buses().borrow().get(&id).map(|b| b.style),
        }
        .unwrap_or_default();

        let joined = plugin.ports.joined(side, index);
        let port = index as u8;

        let open = link.callback(move |()| Msg::ShowPortRoutes(id, side));

        // A port is a port: both sides carry a meter, and both read it the same
        // way. What is rendered for them is asked for by `PluginOutsWatch`
        // below, so nothing is measured while this editor is shut.
        let source = match side {
            Direction::Input => SampleSource::PluginIn(host, id, port),
            Direction::Output => SampleSource::PluginOut(host, id, port),
        };

        let chips = match side {
            Direction::Input => {
                let mut chips = self.key_chips(ctx, plugin, port);
                chips.extend(self.key_plugin_select(ctx, plugin, port));
                chips
            }
            Direction::Output => self.tap_chips(ctx, plugin, port),
        };

        let silent = match side {
            Direction::Input => self.key_plugin_silent(ctx, plugin, port),
            Direction::Output => Html::default(),
        };

        html! {
            <div class={classes!(stack(Gap::Tight), class::PLUGIN_PORT, class::FORM_WIDE)} key={format!("{}:{port}", side.port_name())}>
                <div
                    class={classes!(ClusterProps { gap: Gap::Normal, justify: Justify::Start, align: Align::Center, nowrap: true, ..Default::default() }.classes(), class::PLUGIN_PORT_ROW)}
                    data-test="plugin-port-row"
                    data-side={side.port_name()}
                    data-port={port.to_string()}
                >
                    <Channel
                        {style}
                        {source}
                        onclick={Some(open)}
                        data_test="plugin-port-open"
                        title={self.l10n.text("window-routing-open")}
                    >{name}</Channel>
                    <InlineToggle
                        test="plugin-port-chain"
                        pressed={joined}
                        title={self.l10n.text("routing-in-chain-hint")}
                        onclick={link.callback(move |e: MouseEvent| {
                            e.stop_propagation();
                            Msg::ToggleChainPort(id, side, port)
                        })}
                    >
                        <icon name={if joined { "link" } else { "arrow-turn-down-right" }} />
                    </InlineToggle>
                    <div class={classes!(ClusterProps { gap: Gap::Snug, justify: Justify::Start, align: Align::Stretch, ..Default::default() }.classes(), sockel::class::GROW)}>{for chips}</div>
                </div>
                {silent}
                {self.chain_map(ctx, plugin, side, port)}
            </div>
        }
    }

    /// **How the chain crosses one port, channel by channel.**
    ///
    /// The same crossings the routing window draws against the chain's own line,
    /// and drawn the same way: a little matrix of `LinkToggle`s with the
    /// channels it runs between down the side and across the top, so that a
    /// press here is the press it is over there. Down the side is where the
    /// signal comes from -- the strip on an input, the plugin on an output --
    /// and across the top is where it reaches.
    ///
    /// Drawn only where there is a choice: a plugin as wide as the strip it
    /// stands in, wired the natural way, has one crossing per channel and no
    /// decision in them, so the port keeps to its one row.
    ///
    /// **A MIDI port has no channels to cross**, so it keeps to its one row
    /// whatever the widths on either side of it are: it is one endpoint either
    /// joined to the chain or taken off it, which is the switch on the row.
    ///
    /// Drawn as a grid, inset under the port's own row -- the same inset the
    /// routing window uses -- so wiring a port here and wiring it there read as
    /// one gesture. The corner cell is left empty but present, holding its
    /// place rather than giving it up, or every crossing below it would land a
    /// column short of where its channel head says it is.
    fn chain_map(&self, ctx: &Context<Self>, plugin: &Plugin, side: Direction, port: u8) -> Html {
        if !plugin.ports.joined(side, usize::from(port)) {
            return Html::default();
        }

        if plugin.port_signal(side, usize::from(port)).is_midi() {
            return Html::default();
        }

        let host = ctx.props().host;
        let widths = self.chain_widths(host, plugin, side);
        let stored = plugin.ports.channels(side, usize::from(port));

        if widths.0 == widths.1 && stored.is_auto() {
            return Html::default();
        }

        let id = plugin.id;
        let link = ctx.link();
        let map = stored.resolve(widths.0, widths.1);

        let heads = (0..widths.1).map(|to| {
            html! {
                <span key={format!("to:{to}")}>
                    {channel_side(to, widths.1)}
                </span>
            }
        });

        let rows = (0..widths.0).flat_map(move |from| {
            let head = html! {
                <span key={format!("from:{from}")}>
                    {channel_side(from, widths.0)}
                </span>
            };

            let cells = (0..widths.1).map(move |to| {
                let title = AttrValue::from(self.l10n.msg(
                    "fx-chain-cross",
                    &args([
                        ("from", channel_side(from, widths.0)),
                        ("to", channel_side(to, widths.1)),
                    ]),
                ));

                html! {
                    <section
                        class={class::PLUGIN_CHAIN_CELL}
                        key={format!("{from}:{to}")}
                        data-test="plugin-chain-cross"
                        data-from={from.to_string()}
                        data-to={to.to_string()}
                    >
                        <LinkToggle
                            checked={map.get(from, to)}
                            {title}
                            onclick={link.callback(move |()| {
                                Msg::ToggleChainChannel(id, side, port, from, to)
                            })} />
                    </section>
                }
            });

            core::iter::once(head).chain(cells)
        });

        html! {
            <div
                class={class::PLUGIN_CHAIN_MAP}
                data-test="plugin-chain-map"
                title={self.l10n.text("fx-chain-map-hint")}
                style={format!("grid-template-columns: auto repeat({}, auto);", widths.1)}
            >
                <span class={class::PLUGIN_CHAIN_CORNER} />
                { for heads }
                { for rows }
            </div>
        }
    }

    /// **What one of the plugin's inputs is reading, where it reads off a
    /// strip**: the strip, and the point on it the signal is taken from. The
    /// matrix makes and breaks the key itself; the tap point is a property of
    /// the key rather than a crossing, so it is chosen here.
    fn key_chips(&self, ctx: &Context<Self>, plugin: &Plugin, input: u8) -> Vec<Html> {
        let Some(key) = plugin
            .key(usize::from(input))
            .filter(|key| key.is_keyed() && key.source_plugin().is_none())
        else {
            return Vec::new();
        };

        let id = plugin.id;
        let ports = self.global.ports().borrow();

        let (name, style) = match ports.get(&key.port) {
            Some(port) => (AttrValue::from(port.name.clone()), port.style),
            None => (
                self.l10n.text("fx-out-tap-missing").into(),
                Style::default(),
            ),
        };

        let link = ctx.link();

        vec![
            html! {
                <button
                    type="button"
                    class={classes!(class::CHIP, class::PLUGIN_PORT_KEY)}
                    style={style.port_style()}
                    title={self.l10n.text("window-routing-open")}
                    data-test="plugin-port-key"
                    onclick={link.callback(move |_: MouseEvent| {
                        Msg::ShowPortRoutes(id, Direction::Input)
                    })}
                >
                    <icon name="arrow-turn-down-right" class={class::OUT_TAP_GLYPH} aria-hidden="true" />
                    <span>{name}</span>
                </button>
            },
            html! {
                <TapSelect
                    current={key.insertion}
                    prompt={self.l10n.text("fx-key-tap")}
                    help={self.l10n.text("fx-key-tap-hint")}
                    test="plugin-key-tap"
                    onchange={link.callback(move |insertion| Msg::SetKeyTap(id, insertion))} />
            },
        ]
    }

    /// **Which earlier effect in this chain one of the plugin's inputs listens
    /// to.** Only the effects that run before it on the same side of the fader
    /// are offered, named as the chain names them: what leaves each, and each
    /// of its outputs by name where it declares more than one. Choosing one
    /// takes the input off the chain, and choosing none puts it back. Offered on
    /// an audio input only, and only where there is an earlier effect to choose
    /// or a choice already standing.
    fn key_plugin_select(&self, ctx: &Context<Self>, plugin: &Plugin, input: u8) -> Option<Html> {
        let host = ctx.props().host;
        let id = plugin.id;

        if plugin
            .port_signal(Direction::Input, usize::from(input))
            .is_midi()
        {
            return None;
        }

        let plugins = self.global.plugins().borrow();
        let chain = plugins.chain(host);

        let current = plugin
            .key(usize::from(input))
            .and_then(|key| Some((key.source_plugin()?, key.output)));

        let output_label = |other: &Plugin, output: u8| {
            let name = other
                .port_name(Direction::Output, usize::from(output))
                .unwrap_or_default();

            AttrValue::from(format!("{} {name}", other.tag(&self.l10n)))
        };

        let earlier = chain
            .iter()
            .filter(|other| api::key_standing(chain, id, other.id) == api::KeyStanding::Earlier)
            .flat_map(|other| {
                let leaves = Choice::new(Some((other.id, None)), other.tag(&self.l10n))
                    .key(other.id.to_string());

                let outputs = other.outputs().len();

                let named = (0..outputs)
                    .filter(move |_| outputs > 1)
                    .map(move |output| output as u8)
                    .map(|output| {
                        Choice::new(Some((other.id, Some(output))), output_label(other, output))
                            .key(format!("{}:{output}", other.id))
                    });

                core::iter::once(leaves).chain(named)
            })
            .collect::<Vec<_>>();

        if earlier.is_empty() && current.is_none() {
            return None;
        }

        let options =
            core::iter::once(Choice::new(None, self.l10n.text("fx-key-plugin-none")).key("none"))
                .chain(earlier)
                .collect::<Vec<_>>();

        let current_label = current.map(|(source, output)| {
            chain.iter().find(|other| other.id == source).map_or_else(
                || self.l10n.text("fx-key-plugin-gone").into(),
                |other| match output {
                    Some(output) => output_label(other, output),
                    None => other.tag(&self.l10n),
                },
            )
        });

        let link = ctx.link();

        Some(html! {
            <Select<Option<(PluginId, Option<u8>)>>
                {current}
                {options}
                {current_label}
                prompt={self.l10n.text("fx-key-plugin")}
                help={self.l10n.text("fx-key-plugin-hint")}
                test="plugin-key-plugin"
                onchange={link.callback(move |source| Msg::SetKeyPlugin(id, input, source))} />
        })
    }

    /// **Why an input keyed off another effect hears nothing**, where it does:
    /// the effect was removed, or no longer runs before this one.
    fn key_plugin_silent(&self, ctx: &Context<Self>, plugin: &Plugin, input: u8) -> Html {
        let Some(source) = plugin
            .key(usize::from(input))
            .and_then(|key| key.source_plugin())
        else {
            return Html::default();
        };

        let plugins = self.global.plugins().borrow();
        let chain = plugins.chain(ctx.props().host);

        let why = match api::key_standing(chain, plugin.id, source) {
            api::KeyStanding::Earlier => return Html::default(),
            api::KeyStanding::NotBefore => "fx-key-plugin-after",
            api::KeyStanding::Missing => "fx-key-plugin-missing",
        };

        html! {
            <p class={class::FORM_HINT} data-test="plugin-key-plugin-silent" data-why={why}>
                {self.l10n.text(why)}
            </p>
        }
    }

    /// Everywhere one of the plugin's outputs is delivered.
    fn tap_chips(&self, ctx: &Context<Self>, plugin: &Plugin, output: u8) -> Vec<Html> {
        let id = plugin.id;
        let link = ctx.link();
        let ports = self.global.ports().borrow();
        let buses = self.global.buses().borrow();

        plugin
            .taps
            .iter()
            .filter(|tap| tap.output == output)
            .map(|tap| {
                // A tap reaches an output port or a bus, and the chip says which
                // by wearing that end's own colour.
                let named = match tap.to {
                    api::TapTarget::Port { id } => ports
                        .get(&id)
                        .map(|port| (AttrValue::from(port.name.clone()), port.style)),
                    api::TapTarget::Bus { id } => buses
                        .get(&id)
                        .map(|bus| (AttrValue::from(bus.name.clone()), bus.style)),
                };

                let (name, style) = named.unwrap_or_else(|| {
                    (
                        self.l10n.text("fx-out-tap-missing").into(),
                        Style::default(),
                    )
                });

                html! {
                    <button
                        type="button"
                        key={format!("{:?}", tap.to)}
                        class={classes!(class::CHIP, class::PLUGIN_OUT_TAP)}
                        style={style.port_style()}
                        title={self.l10n.text("window-routing-open")}
                        data-test="plugin-out-tap"
                        onclick={link.callback(move |_: MouseEvent| {
                            Msg::ShowPortRoutes(id, Direction::Output)
                        })}
                    >
                        <icon
                            name="arrow-turn-down-right" class={class::OUT_TAP_GLYPH}
                            aria-hidden="true"
                        />
                        <span>{name}</span>
                    </button>
                }
            })
            .collect()
    }

    /// Which section of an equalizer is being worked on.
    fn section_of(&self, plugin: &Plugin) -> Section {
        match self.section {
            Section::Band(index) if index >= plugin.bands() => Section::HighPass,
            section => section,
        }
    }

    /// Work on a section, and say so.
    fn set_section(&mut self, ctx: &Context<Self>, section: Section) {
        self.section = section;
        ctx.props().onsection.emit(Some(section));
    }

    /// The equalizer's editor: its response with a handle per section, the
    /// sections themselves, and the controls of whichever one is selected.
    fn equalizer(&self, ctx: &Context<Self>, plugin: &Plugin, rate: f32) -> Html {
        let target = SampleTarget::Plugin {
            host: ctx.props().host,
            id: plugin.id,
        };

        let id = plugin.id;
        let link = ctx.link();
        let selected = self.section_of(plugin);
        let bands = plugin.bands();
        let enabled = plugin.flag(selected.enabled());

        let sections = Section::all(plugin).map(|section| {
            let onclick = link.callback(move |_: MouseEvent| Msg::SelectSection(section));

            html! {
                <button
                    type="button"
                    class={classes!(
                        class::CHIP,
                        (section == selected).then_some(class::SELECTED),
                        (!plugin.flag(section.enabled())).then_some(class::BYPASSED),
                    )}
                    {onclick}
                >
                    {section.title(plugin, &self.l10n)}
                </button>
            }
        });

        let add = (bands < eq::MAX_BANDS).then(|| {
            let onclick = link.callback(move |_: MouseEvent| Msg::AddBand(id, None));

            html! {
                <button type="button" class={class::EQ_ADD} {onclick} title={self.l10n.text("eq-add-band")}>
                    <icon name="plus" />
                </button>
            }
        });

        let remove = match selected {
            Section::Band(index) => {
                let onclick = link.callback(move |_: MouseEvent| Msg::RemoveBand(id, index));

                Some(html! {
                    <button class={class::PLUGIN_REMOVE} {onclick} title={self.l10n.text("eq-remove-band")}>
                        <icon name="trash" />
                    </button>
                })
            }
            Section::HighPass | Section::LowPass => None,
        };

        let ontoggle = link.callback(move |_: MouseEvent| Msg::ToggleSection(id, selected));

        let controls = selected.params().into_iter().map(|index| {
            let param = eq_ui::param(index);
            let name = param.key.rsplit('.').next().unwrap_or(param.key);
            self.control(ctx, plugin, param, label_of(name))
        });

        let output = eq_ui::param(eq::OUTPUT_GAIN);

        html! {
            <>
                <div class={class::FORM_WIDE}>
                <EqPlot
                    plugin={plugin.clone()}
                    {rate}
                    {target}
                    {selected}
                    onselect={link.callback(Msg::SelectSection)}
                    onmove={link.callback(move |moved: Move| Msg::MoveSection(id, moved))}
                    onresonate={link.callback(move |q: Resonate| Msg::ResonateSection(id, q))}
                    ontoggle={link.callback(move |section: Section| Msg::ToggleSection(id, section))}
                    onadd={link.callback(move |band: NewBand| Msg::AddBand(id, Some(band)))}
                />
                </div>

                <div class={classes!(ClusterProps { gap: Gap::Snug, justify: Justify::Start, align: Align::Stretch, nowrap: true, ..Default::default() }.classes(), class::FORM_WIDE)}>
                    <div class={classes!(ClusterProps { gap: Gap::Normal, justify: Justify::Start, align: Align::Stretch, ..Default::default() }.classes(), class::EQ_SECTIONS)}>{ for sections }</div>
                    {add}
                </div>

                <div class={classes!(ClusterProps { gap: Gap::Snug, justify: Justify::Start, align: Align::Center, nowrap: true, ..Default::default() }.classes(), class::FORM_WIDE)}>
                    <button
                        class={class::PLUGIN_POWER}
                        onclick={ontoggle}
                        title={self.l10n.text(if enabled { "fx-bypass" } else { "fx-engage" })}
                    >
                        <icon name="power" />
                    </button>
                    <h6 class={classes!(class::EQ_SECTION_TITLE, class::FILL)}>{selected.title(plugin, &self.l10n)}</h6>
                    {remove}
                </div>
                { for controls }
                { self.control(ctx, plugin, output, label_of(output.key)) }
            </>
        }
    }

    /// The switch that takes an expander's slope away, which is what makes it a
    /// gate. Sized as the editor scales its row rather than at the generic chip
    /// size, so it reads at the same size as the parameter beside it.
    fn gate(&self, ctx: &Context<Self>, plugin: &Plugin, on: bool) -> Html {
        let id = plugin.id;

        let Some(param) = plugin.params().get(expander::GATE) else {
            return Html::default();
        };

        let onclick = ctx.link().callback(move |event: MouseEvent| {
            event.stop_propagation();
            Msg::SetParam(id, param, Setting::Bool(!on))
        });

        html! {
            <Toggle
                class={classes!(class::CHIP, class::PLUGIN_PARAM_GATE, on.then_some(class::SELECTED))}
                pressed={on}
                test="plugin-gate"
                control={param
                    .key
                    .parse()
                    .ok()
                    .map(|key| ControlAddress::Param { host: ctx.props().host, plugin: id, key }.to_string())}
                title={self.l10n.text("fx-gate-hint")}
                {onclick}
            >
                {self.l10n.text("fx-gate")}
            </Toggle>
        }
    }

    /// **The blue strip under one parameter's travel**, saying how much of it a
    /// MIDI mapping reaches. Draws nothing where nothing is mapped, which is
    /// almost everywhere; see [`RangeStrip`].
    fn param_address(
        &self,
        ctx: &Context<Self>,
        param: &'static ParamDesc,
        id: PluginId,
    ) -> Option<ControlAddress> {
        Some(ControlAddress::Param {
            host: ctx.props().host,
            plugin: id,
            key: param.key.parse().ok()?,
        })
    }

    /// One parameter's control, chosen by what the parameter means.
    fn control(
        &self,
        ctx: &Context<Self>,
        plugin: &Plugin,
        param: &'static ParamDesc,
        name: String,
    ) -> Html {
        self.control_with(ctx, plugin, param, name, Extra::default())
    }

    /// The same, for a row that is not only its own parameter. See [`Extra`].
    ///
    /// **The row is a plain box and not a `<label>`.** It labelled nothing while
    /// its controls were a toggle and a slider, and the moment the reading opens
    /// as a field it would label *that*: a press anywhere else on the row —  the
    /// slider's own travel included — would be forwarded to the field, so the
    /// knob could not be taken hold of while a number was being typed.
    fn control_with(
        &self,
        ctx: &Context<Self>,
        plugin: &Plugin,
        param: &'static ParamDesc,
        name: String,
        extra: Extra,
    ) -> Html {
        let id = plugin.id;
        let link = ctx.link();
        let value = plugin.value(param);

        let shown = extra.taken.unwrap_or(value);
        let taken = extra.taken.is_some();

        let cycling = matches!(param.unit, Unit::Choice(..));

        let printed = match cycling {
            true => String::new(),
            false => format_value(param, shown),
        };
        let onreset = link.callback(move |event: MouseEvent| {
            event.prevent_default();
            Msg::SetParam(id, param, param.default_setting())
        });

        let body = match param.unit {
            Unit::Bool => {
                let onchange =
                    link.callback(move |on: bool| Msg::SetParam(id, param, Setting::Bool(on)));

                html! {
                    <sockel::Checkbox checked={plugin.is_on(param)} testid={param.key} on_change={onchange} />
                }
            }
            Unit::Choice(names) => {
                let selected = plugin.count(param).max(0) as usize;

                let options = names
                    .iter()
                    .enumerate()
                    .map(|(index, name)| Choice::new(index, AttrValue::from(*name)))
                    .collect::<Vec<_>>();

                html! {
                    <Select<usize>
                        current={selected}
                        options={options}
                        prompt={AttrValue::from(name.clone())}
                        test={param.key}
                        onchange={link.callback(move |index: usize| {
                            Msg::SetParam(id, param, Setting::Int(index as i64))
                        })} />
                }
            }
            Unit::Count | Unit::Semitones => {
                html! {
                    <Slider
                        value={plugin.count(param) as i32}
                        min={param.min_i64() as i32}
                        max={param.max_i64() as i32}
                        detent={param.default_i64() as i32}
                        notch={COUNT_NOTCH}
                        address={self.param_address(ctx, param, id)}
                        title={AttrValue::from(name.clone())}
                        reading={AttrValue::from(printed.clone())}
                        onchange={link.callback(move |count: i32| {
                            Msg::SetParam(id, param, Setting::Int(i64::from(count)))
                        })} />
                }
            }
            _ => {
                let position = to_slider(param, value);

                html! {
                    <Slider
                        value={position as i32}
                        min=0
                        max={STEPS as i32}
                        detent={to_slider(param, param.default_f32()) as i32}
                        notch={NOTCH}
                        disabled={taken}
                        address={self.param_address(ctx, param, id)}
                        title={AttrValue::from(name.clone())}
                        reading={AttrValue::from(printed.clone())}
                        onchange={link.callback(move |at: i32| {
                            Msg::SetParam(id, param, Setting::Real(from_slider(param, f64::from(at))))
                        })} />
                }
            }
        };

        let beside = html! { <div class={ClusterProps { gap: Gap::Normal, justify: Justify::Start, align: Align::Center, nowrap: true, ..Default::default() }.classes()}>{for extra.beside}</div> };

        let (body, value) = match param.unit {
            Unit::Bool | Unit::Choice(..) => (
                html! { <div class={class::PLUGIN_PARAM_WIDE}>{body}</div> },
                Html::default(),
            ),
            _ => (
                body,
                html! {
                    <ValueField<Setting>
                        class={classes!(class::PLUGIN_PARAM_VALUE)}
                        reading={AttrValue::from(printed)}
                        title={self.l10n.text("fx-value-type")}
                        disabled={taken}
                        parse={Callback::from(move |typed: AttrValue| parse_setting(param, &typed))}
                        oncommit={link.callback(move |setting: Setting| {
                            Msg::SetParam(id, param, setting)
                        })} />
                },
            ),
        };

        let select_hint = AttrValue::from(
            self.l10n
                .msg("fx-param-select-hint", &args([("name", name.as_str())])),
        );
        let reset_hint = AttrValue::from(
            self.l10n
                .msg("fx-param-reset-hint", &args([("name", name.as_str())])),
        );

        let reading = html! {
            <>
                <span class={classes!(class::FORM_LABEL, class::PLUGIN_PARAM_NAME)}>{name}</span>
                {body}
                {value}
                {beside}
            </>
        };

        let address = param.key.parse().ok().map(|key| {
            ControlAddress::Param {
                host: ctx.props().host,
                plugin: id,
                key,
            }
            .to_string()
        });

        if cycling {
            return html! {
                <div
                    class={class::PLUGIN_PARAM}
                    title={select_hint}
                    data-control={address}
                >
                    {reading}
                </div>
            };
        }

        html! {
            <div
                class={class::PLUGIN_PARAM}
                title={reset_hint}
                data-control={address}
                ondblclick={onreset}
            >
                {reading}
            </div>
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Section, selected_band_for_delete};
    use crate::l10n::{Locale, args};
    use crate::param::label_of;

    /// **A parameter tooltip names the parameter the way its own label does**,
    /// not by its internal key, and the wording comes from the locale catalog
    /// rather than being built in code.
    #[test]
    fn param_tooltips_name_the_parameter_by_its_displayed_label() {
        let l10n = crate::l10n::phrases(Locale::EN_US);
        let name = label_of("eq.band[0].freq");
        assert_eq!(name, "Eq band 0 freq");

        let select_hint = l10n.msg("fx-param-select-hint", &args([("name", name.as_str())]));
        let reset_hint = l10n.msg("fx-param-reset-hint", &args([("name", name.as_str())]));

        assert!(
            select_hint.contains(&name),
            "select hint does not name the parameter: {select_hint}"
        );
        assert!(
            !select_hint.contains("eq.band"),
            "select hint leaks the internal key: {select_hint}"
        );

        assert!(
            reset_hint.contains(&name),
            "reset hint does not name the parameter: {reset_hint}"
        );
        assert!(
            !reset_hint.contains("eq.band"),
            "reset hint leaks the internal key: {reset_hint}"
        );
    }

    #[test]
    fn delete_only_targets_a_selected_bell_band() {
        assert_eq!(
            selected_band_for_delete("Delete", Section::Band(4)),
            Some(4)
        );
        assert_eq!(
            selected_band_for_delete("Backspace", Section::Band(4)),
            None
        );
        assert_eq!(selected_band_for_delete("Delete", Section::HighPass), None);
        assert_eq!(selected_band_for_delete("Delete", Section::LowPass), None);
    }
}
