//! Level meters.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};

use api::{BusId, ChainHost, Insertion, PluginId, PortId, SampleTarget, ValueExt};
use musli::{Decode, Encode};

use yew::prelude::*;

use crate::class;
use crate::components::PressReadout;
use crate::components::ballistics::{
    Attack, Ballistics, FrameClock, PeakHold, PeakMarker, Release,
};
use crate::ctx::link_ctx;
use crate::l10n::Phrases;
use crate::ui::said;
use crate::{GlobalSamples, gain};

/// The full travel of a meter, in the knob units [`gain::from_gain`] produces.
/// Ballistics are resolved against this, so a named rate means the same here as
/// it does on the analyzer's dB scale.
const SPAN: f32 = 1200.0;

/// Stored under the database's `meters` config key. Bumped only if the shape
/// changes incompatibly; an unrecognized version falls back to the defaults
/// rather than to a half-read setting.
const METERS_VERSION: u32 = 1;

/// JSON envelope for [`MeterConfig`].
#[derive(Debug, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
struct StoredMeters {
    version: u32,
    #[musli(skip_default)]
    attack: Attack,
    #[musli(skip_default)]
    release: Release,
    #[musli(skip_default)]
    peak: PeakHold,
    #[musli(skip_default)]
    headroom: Headroom,
    #[musli(skip_default)]
    silence: Silence,
}

/// How every meter in the mixer behaves.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct MeterConfig {
    pub(crate) attack: Attack,
    pub(crate) release: Release,
    pub(crate) peak: PeakHold,
    pub(crate) headroom: Headroom,
    pub(crate) silence: Silence,
}

impl MeterConfig {
    /// The configuration key these settings are stored under.
    pub(crate) const KEY: api::ConfigKey = api::ConfigField::Meters.key();

    /// Ballistics are global for the same reason they are not per-target: a
    /// meter is read by comparison, and two sessions reading the same signal
    /// differently would be two different answers to one question.
    pub(crate) const SCOPE: api::ConfigScope = api::ConfigScope::Global;

    /// Read the settings back, or `None` if the payload is not a version this
    /// build understands.
    pub(crate) fn decode(value: &api::Value) -> Option<Self> {
        let stored: StoredMeters = value.decode()?;

        if stored.version != METERS_VERSION {
            return None;
        }

        Some(Self {
            attack: stored.attack,
            release: stored.release,
            peak: stored.peak,
            headroom: stored.headroom,
            silence: stored.silence,
        })
    }

    pub(crate) fn encode(&self) -> Option<api::Value> {
        api::value_of(&StoredMeters {
            version: METERS_VERSION,
            attack: self.attack,
            release: self.release,
            peak: self.peak,
            headroom: self.headroom,
            silence: self.silence,
        })
    }

    #[inline]
    fn ballistics(&self) -> Ballistics {
        Ballistics::new(self.attack, self.release)
    }
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SampleSource {
    #[default]
    None,
    Port(PortId),
    BusInput(BusId, PortId),
    Bus(BusId),
    PluginOut(ChainHost, PluginId, u8),
    PluginIn(ChainHost, PluginId, u8),
    ChainIn(ChainHost),
    ChainOut(ChainHost),
    /// One of the taps a port or bus strip meters at.
    Tap(ChainHost, Insertion),
}

impl SampleSource {
    /// The metering target this source reads, if any.
    #[inline]
    pub(crate) fn target(self) -> Option<SampleTarget> {
        match self {
            SampleSource::None => None,
            SampleSource::Port(id) => Some(SampleTarget::Port { id }),
            SampleSource::BusInput(bus, port) => Some(SampleTarget::BusInput { bus, port }),
            SampleSource::Bus(id) => Some(SampleTarget::Bus { id }),
            SampleSource::PluginOut(host, id, output) => {
                Some(SampleTarget::PluginOut { host, id, output })
            }
            SampleSource::PluginIn(host, id, input) => {
                Some(SampleTarget::PluginIn { host, id, input })
            }
            SampleSource::ChainIn(host) => Some(SampleTarget::ChainIn { host }),
            SampleSource::ChainOut(host) => Some(SampleTarget::ChainOut { host }),
            SampleSource::Tap(host, at) => Some(SampleTarget::Tap { host, at }),
        }
    }
}

/// Identifies plugin-output watches to the server, per component instance.
static NEXT_OUT_VIEW_ID: AtomicU32 = AtomicU32::new(1);

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct PluginOutsWatchProps {
    pub(crate) host: ChainHost,
    pub(crate) plugin: PluginId,
    /// Whether the plugin's live plot is drawn as well, which is the one thing
    /// its levels are read for.
    #[prop_or_default]
    pub(crate) levels: bool,
}

pub(crate) enum PluginOutsWatchMsg {
    Reconnected,
}

/// The ask behind a plugin-output meter.
pub(crate) struct PluginOutsWatch {
    global: crate::Global,
    _global_handle: Option<ContextHandle<crate::Global>>,
    _connection: crate::state::Listener<()>,
    view_id: u32,
}

impl PluginOutsWatch {
    /// State the watch as the props currently aim it. The view identifier stays
    /// the same, so a re-aim moves the watch rather than leaking one.
    fn register(&self, ctx: &Context<Self>) {
        let props = ctx.props();

        self.global
            .set_plugin_out_view(self.view_id, props.host, props.plugin, props.levels);
    }
}

impl Component for PluginOutsWatch {
    type Message = PluginOutsWatchMsg;
    type Properties = PluginOutsWatchProps;

    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) =
            link_ctx::<Self, crate::Global>(ctx.link(), Callback::noop());

        let _connection =
            global.on_connection(ctx.link().callback(|()| PluginOutsWatchMsg::Reconnected));

        let this = Self {
            global,
            _global_handle,
            _connection,
            view_id: NEXT_OUT_VIEW_ID.fetch_add(1, Ordering::Relaxed),
        };

        this.register(ctx);
        this
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            PluginOutsWatchMsg::Reconnected => self.register(ctx),
        }

        false
    }

    fn changed(&mut self, ctx: &Context<Self>, old: &Self::Properties) -> bool {
        if ctx.props() != old {
            self.register(ctx);
        }

        false
    }

    fn destroy(&mut self, _: &Context<Self>) {
        self.global.remove_plugin_out_view(self.view_id);
    }

    fn view(&self, _: &Context<Self>) -> Html {
        Html::default()
    }
}

/// One meter's memory: where its bar and its marker have got to.
#[derive(Default)]
struct Motion {
    clock: FrameClock,
    level: f32,
    peak: PeakMarker,
    epoch: u32,
}

pub(crate) enum Msg {
    SetSamples(GlobalSamples),
    SetConfig(MeterConfig),
}

/// Everything the two meter shapes have in common: the state they read, the
/// settings they follow, and the memory that turns a level into a movement.
struct MeterCore {
    samples: GlobalSamples,
    _samples_handle: Option<ContextHandle<GlobalSamples>>,
    config: MeterConfig,
    _config_handle: Option<ContextHandle<MeterConfig>>,
    motion: RefCell<Motion>,
}

impl MeterCore {
    fn create<C>(ctx: &Context<C>) -> Self
    where
        C: Component,
        Msg: Into<C::Message>,
    {
        let (samples, _samples_handle) = link_ctx(ctx.link(), ctx.link().callback(Msg::SetSamples));

        let (config, _config_handle) = link_ctx(ctx.link(), ctx.link().callback(Msg::SetConfig));

        Self {
            samples,
            _samples_handle,
            config,
            _config_handle,
            motion: RefCell::new(Motion::default()),
        }
    }

    fn update(&mut self, msg: Msg) -> bool {
        match msg {
            Msg::SetSamples(samples) => self.samples = samples,
            Msg::SetConfig(config) => self.config = config,
        }

        true
    }

    /// The levels published for `target`, or silence if it has none.
    fn levels(&self, target: Option<SampleTarget>) -> api::MeterLevels {
        match target {
            Some(target) => self.samples.samples().borrow().get(target),
            None => Default::default(),
        }
    }

    /// What a MIDI bar reads: the velocity of whatever last drove this target.
    fn midi_level(&self, target: Option<SampleTarget>, fallback: f32) -> f32 {
        let Some(target) = target else {
            return fallback;
        };

        self.samples.samples().borrow().get(target).midi
    }

    /// Advance one frame against `incoming` (a linear gain) and return the bar
    /// and the marker in the knob units [`gain::from_gain`] produces.
    fn advance_position(
        &self,
        source: Option<SampleTarget>,
        incoming: f32,
        midi: bool,
    ) -> (f32, Option<f32>) {
        let target = reading_position(incoming, midi, self.config.silence.position());

        let mut motion = self.motion.borrow_mut();
        let Motion {
            clock,
            level,
            peak,
            epoch,
        } = &mut *motion;

        if let Some(source) = source {
            let latest = self.samples.peak_epoch(source);

            if *epoch != latest {
                *epoch = latest;
                peak.reset();
            }
        }

        let elapsed = clock.tick();
        *level = self
            .config
            .ballistics()
            .advance(*level, target, elapsed, SPAN);

        let peak = peak.advance(*level, elapsed, self.config.peak, self.config.release, SPAN);

        (*level, peak)
    }

    /// A reading handed in, placed on the meter's travel as a percentage and
    /// with no ballistics.
    ///
    /// A fed reading is already a fold with a window of its own, and whoever
    /// feeds it redraws only while that window is open. A fall spread over
    /// frames would therefore stop wherever the last redraw left it and stand
    /// there, which is a meter that lies about what is arriving.
    fn hold(&self, incoming: f32, midi: bool) -> f32 {
        let floor = self.config.silence.position();
        above(reading_position(incoming, midi, floor), floor) * 100.0
    }

    /// The same, as percentages of the meter's travel.
    fn advance(
        &self,
        source: Option<SampleTarget>,
        incoming: f32,
        midi: bool,
    ) -> (f32, Option<f32>) {
        let (level, peak) = self.advance_position(source, incoming, midi);
        let floor = self.config.silence.position();
        let percent = |value: f32| above(value, floor) * 100.0;
        (percent(level), peak.map(percent))
    }
}

/// Where a position on the fader's taper stands on a meter whose bottom is
/// `floor`, in `0.0..=1.0`.
fn above(position: f32, floor: f32) -> f32 {
    ((position - floor) / (SPAN - floor)).clamp(0.0, 1.0)
}

/// How much of its travel a MIDI meter still fills for the softest possible
/// note, as a fraction.
const MIDI_FLOOR: f32 = 0.08;

/// Where a MIDI event stands on a meter whose bottom is `floor`, in the units a
/// bar is held in. The MIDI half of [`above`]'s question, and the reason a MIDI
/// meter does not go through [`gain::from_gain`].
fn reading_position(incoming: f32, midi: bool, floor: f32) -> f32 {
    if midi {
        midi_position(incoming, floor)
    } else {
        gain::from_gain(incoming, gain::FADER_STEPS) as f32
    }
}

fn midi_position(velocity: f32, floor: f32) -> f32 {
    if velocity <= 0.0 {
        return 0.0;
    }

    let height = MIDI_FLOOR + velocity.clamp(0.0, 1.0) * (1.0 - MIDI_FLOOR);
    floor + (SPAN - floor) * height
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct MeterProps {
    pub(crate) sample_source: SampleSource,
    #[prop_or_default]
    pub(crate) channel: Option<usize>,
    #[prop_or_default]
    pub(crate) midi: bool,
    #[prop_or_default]
    pub(crate) with: Rc<[SampleSource]>,
    #[prop_or_default]
    pub(crate) class: Classes,
    /// Why this meter is greyed, for a meter that is drawn beside a control it
    /// cannot measure.
    #[prop_or_default]
    pub(crate) title: Option<AttrValue>,
}

/// What a meter is drawn with, merged once; see [`Meter::class`].
fn meter_class(props: &MeterProps) -> Classes {
    classes!(
        class::METER,
        props.midi.then_some(class::MIDI),
        props.class.clone()
    )
}

/// The vertical bar beside a fader.
pub(crate) struct Meter {
    core: MeterCore,
    class: Classes,
    stops: AttrValue,
    channel: Option<AttrValue>,
}

impl Component for Meter {
    type Message = Msg;
    type Properties = MeterProps;

    fn create(ctx: &Context<Self>) -> Self {
        let core = MeterCore::create(ctx);

        Self {
            stops: meter_stops(core.config.headroom, core.config.silence),
            core,
            class: meter_class(ctx.props()),
            channel: channel_attr(ctx.props().channel),
        }
    }

    fn update(&mut self, _: &Context<Self>, msg: Self::Message) -> bool {
        let redraw = self.core.update(msg);
        self.stops = meter_stops(self.core.config.headroom, self.core.config.silence);
        redraw
    }

    fn changed(&mut self, ctx: &Context<Self>, old: &Self::Properties) -> bool {
        if ctx.props().class != old.class || ctx.props().midi != old.midi {
            self.class = meter_class(ctx.props());
        }

        if ctx.props().channel != old.channel {
            self.channel = channel_attr(ctx.props().channel);
        }

        true
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let source = ctx.props().sample_source.target();
        let levels = self.core.levels(source);

        let level = match ctx.props().channel {
            Some(channel) => levels.channel(channel),
            None => levels.peak(),
        };

        let level = match ctx.props().midi {
            true => self.core.midi_level(source, level),
            false => level,
        };

        let level =
            ctx.props()
                .with
                .iter()
                .map(|source| source.target())
                .fold(level, |loudest, target| {
                    let levels = self.core.levels(target);

                    let level = match ctx.props().midi {
                        true => self.core.midi_level(target, levels.peak()),
                        false => levels.peak(),
                    };

                    loudest.max(level)
                });

        let (bar, peak) = self.core.advance(source, level, ctx.props().midi);

        let cover = 100.0 - bar;

        html! {
            <section
                class={&self.class}
                style={&self.stops}
                data-midi={said(ctx.props().midi)}
                data-channel={self.channel.clone()}
                data-level={(bar.round() as i32).to_string()}
                title={ctx.props().title.clone()}
            >
                <section class={class::METER_COVER} style={format!("height: {cover:.1}%")}></section>

                if let Some(peak) = peak {
                    <section class={class::METER_PEAK} style={format!("bottom: {peak:.1}%")}></section>
                }
            </section>
        }
    }
}

/// A line meter reads a metering target, or a level handed to it.
#[derive(Properties, Clone, PartialEq)]
pub(crate) struct LineMeterProps {
    #[prop_or_default]
    pub(crate) target: Option<SampleTarget>,
    #[prop_or_default]
    pub(crate) level: Option<f32>,
    #[prop_or_default]
    pub(crate) with: Rc<[SampleSource]>,
    #[prop_or_default]
    pub(crate) midi: bool,
    #[prop_or_default]
    pub(crate) channel: Option<usize>,
    #[prop_or_default]
    pub(crate) class: Classes,
}

/// A channel as the attribute spells it, or nothing where there is no channel.
fn channel_attr(channel: Option<usize>) -> Option<AttrValue> {
    channel.map(|channel| AttrValue::from(channel.to_string()))
}

/// The horizontal bar that sits beside a name in the routing matrix.
pub(crate) struct LineMeter {
    core: MeterCore,
    stops: AttrValue,
    channel: Option<AttrValue>,
}

impl Component for LineMeter {
    type Message = Msg;
    type Properties = LineMeterProps;

    fn create(ctx: &Context<Self>) -> Self {
        let core = MeterCore::create(ctx);

        Self {
            stops: meter_stops(core.config.headroom, core.config.silence),
            core,
            channel: channel_attr(ctx.props().channel),
        }
    }

    fn update(&mut self, _: &Context<Self>, msg: Self::Message) -> bool {
        let redraw = self.core.update(msg);
        self.stops = meter_stops(self.core.config.headroom, self.core.config.silence);
        redraw
    }

    fn changed(&mut self, ctx: &Context<Self>, old: &Self::Properties) -> bool {
        if ctx.props().channel != old.channel {
            self.channel = channel_attr(ctx.props().channel);
        }

        true
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let target = ctx.props().target;
        let midi = ctx.props().midi;

        let (bar, peak) = match ctx.props().level {
            Some(level) => (self.core.hold(level, midi), None),
            None => {
                let levels = self.core.levels(target);

                let level = match ctx.props().channel {
                    Some(channel) => levels.channel(channel),
                    None => levels.peak(),
                };

                let level = match midi {
                    true => self.core.midi_level(target, level),
                    false => level,
                };

                let level = ctx.props().with.iter().map(|source| source.target()).fold(
                    level,
                    |loudest, target| {
                        let levels = self.core.levels(target);

                        let level = match midi {
                            true => self.core.midi_level(target, levels.peak()),
                            false => levels.peak(),
                        };

                        loudest.max(level)
                    },
                );

                self.core.advance(target, level, midi)
            }
        };

        html! {
            <line-meter
                class={classes!(ctx.props().midi.then_some(class::MIDI), ctx.props().class.clone())}
                style={&self.stops}
                data-midi={said(ctx.props().midi)}
                data-channel={self.channel.clone()}
                data-level={(bar.round() as i32).to_string()}>
                <section class={class::COVER} style={format!("left: {bar:.1}%; right: 0px;")}></section>

                if let Some(peak) = peak {
                    <section class={class::PEAK} style={format!("left: {peak:.1}%")}></section>
                }
            </line-meter>
        }
    }
}

/// Where a reading stops being over, in decibels: zero, because that is where
/// the samples stop fitting and is not a matter of taste.
const PEAK_OVER_DB: f32 = 0.0;

/// How much room a desk is mixed with under full scale, and so where a level
/// stops reading as comfortable.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub(crate) enum Headroom {
    Db24,
    Db20,
    #[default]
    Db18,
    Db12,
    Db6,
}

/// Where a meter's scale bottoms out — the quietest level it is worth drawing.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub(crate) enum Silence {
    Db60,
    Db72,
    Db84,
    Db96,
    #[default]
    Full,
}

impl Silence {
    pub(crate) const ALL: [Self; 5] = [Self::Db60, Self::Db72, Self::Db84, Self::Db96, Self::Full];

    /// The level it bottoms out at.
    pub(crate) fn db(self) -> f32 {
        match self {
            Self::Db60 => -60.0,
            Self::Db72 => -72.0,
            Self::Db84 => -84.0,
            Self::Db96 => -96.0,
            Self::Full => api::fader::FADER_SILENCE_DB,
        }
    }

    /// And where that lands on the fader's travel, in the knob units a meter's
    /// bar is held in.
    fn position(self) -> f32 {
        match self {
            Self::Full => 0.0,
            other => gain::from_gain(10.0f32.powf(other.db() / 20.0), gain::FADER_STEPS) as f32,
        }
    }

    /// What the button reads; see [`Headroom::label`].
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Db60 => "-60 dB",
            Self::Db72 => "-72 dB",
            Self::Db84 => "-84 dB",
            Self::Db96 => "-96 dB",
            Self::Full => "-144 dB",
        }
    }
}

impl Headroom {
    pub(crate) const ALL: [Self; 5] = [Self::Db24, Self::Db20, Self::Db18, Self::Db12, Self::Db6];

    /// Where it puts the boundary.
    pub(crate) fn db(self) -> f32 {
        match self {
            Self::Db24 => -24.0,
            Self::Db20 => -20.0,
            Self::Db18 => -18.0,
            Self::Db12 => -12.0,
            Self::Db6 => -6.0,
        }
    }

    /// What the button reads. The value itself, not a key: it is a number with a
    /// unit on it, which is the same in every language livemix is read in —
    /// exactly as a plugin parameter's reading is (`param::format_value`).
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Db24 => "-24 dB",
            Self::Db20 => "-20 dB",
            Self::Db18 => "-18 dB",
            Self::Db12 => "-12 dB",
            Self::Db6 => "-6 dB",
        }
    }
}

/// Where the three bands of a meter's scale meet, as the two percentages of the
/// travel the stylesheet cuts its gradient at.
pub(crate) fn meter_stops(headroom: Headroom, silence: Silence) -> AttrValue {
    let floor = silence.position();

    let at = |db: f32| {
        let knob = gain::from_gain(10.0f32.powf(db / 20.0), gain::FADER_STEPS) as f32;
        above(knob, floor) * 100.0
    };

    AttrValue::from(format!(
        "--meter-warn:{:.2}%;--meter-over:{:.2}%",
        at(headroom.db()),
        at(PEAK_OVER_DB)
    ))
}

/// Which band a reading of `db` decibels falls in, as the class the stylesheet
/// grounds it with.
fn peak_band(db: f32, headroom: Headroom) -> Option<&'static str> {
    if db == f32::NEG_INFINITY || db.is_nan() {
        None
    } else if db >= PEAK_OVER_DB {
        Some(class::OVER)
    } else if db >= headroom.db() {
        Some(class::WARN)
    } else {
        Some(class::UNDER)
    }
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct PeakReadoutProps {
    pub(crate) sample_source: SampleSource,
    #[prop_or_default]
    pub(crate) class: Classes,
    pub(crate) title: AttrValue,
}

/// The third shape of a meter: the marker's own value, in decibels.
pub(crate) struct PeakReadout {
    core: MeterCore,
    onclick: Callback<MouseEvent>,
}

/// [`PeakReadout`]'s own messages: the core's, and the one press it has.
pub(crate) enum PeakMsg {
    Core(Msg),
    Reset,
}

impl From<Msg> for PeakMsg {
    #[inline]
    fn from(msg: Msg) -> Self {
        Self::Core(msg)
    }
}

impl Component for PeakReadout {
    type Message = PeakMsg;
    type Properties = PeakReadoutProps;

    fn create(ctx: &Context<Self>) -> Self {
        Self {
            core: MeterCore::create(ctx),
            onclick: ctx.link().callback(|_: MouseEvent| PeakMsg::Reset),
        }
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            PeakMsg::Core(msg) => self.core.update(msg),
            PeakMsg::Reset => {
                if let Some(target) = ctx.props().sample_source.target() {
                    self.core.samples.reset_peak(target);
                }

                false
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let source = ctx.props().sample_source.target();
        let levels = self.core.levels(source);

        let (_, peak) = self.core.advance_position(source, levels.peak(), false);

        let gain = peak
            .map(|knob| gain::to_gain(knob.round().max(0.0) as u32, gain::FADER_STEPS))
            .unwrap_or(0.0);

        let band = peak_band(gain::db(gain), self.core.config.headroom);

        html! {
            <PressReadout
                class={classes!(band, ctx.props().class.clone())}
                test="peak"
                title={ctx.props().title.clone()}
                onclick={self.onclick.clone()}
            >
                {gain::to_db(gain).to_string()}
            </PressReadout>
        }
    }
}

/// What a strip's MIDI reading says, decided apart from the words so the
/// mapping from a message can be tested without a catalogue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Said {
    Nothing,
    Note { note: u8, velocity: u8 },
    Released { note: u8 },
    Touch { note: u8, pressure: i32 },
    Control { number: u8, value: i32 },
    Bend { value: i32 },
    Program { number: i32 },
    Pressure { value: i32 },
}

impl Said {
    /// Read one message the way a person mixing would say it. Anything the
    /// desk does not put on a strip's reading is [`Said::Nothing`], which is
    /// also what a channel nobody has played says.
    fn of(message: api::MeterMessage) -> Self {
        let api::MidiMessage::Voice {
            control,
            value,
            held,
        } = message.read()
        else {
            return Self::Nothing;
        };

        match control.kind {
            api::MidiControlKind::Note if held => Self::Note {
                note: control.number,
                velocity: value.clamp(0, i32::from(u8::MAX)) as u8,
            },
            api::MidiControlKind::Note => Self::Released {
                note: control.number,
            },
            api::MidiControlKind::Aftertouch => Self::Touch {
                note: control.number,
                pressure: value,
            },
            api::MidiControlKind::Controller => Self::Control {
                number: control.number,
                value,
            },
            api::MidiControlKind::Bend => Self::Bend {
                value: value - api::BEND_CENTRE,
            },
            api::MidiControlKind::Program => Self::Program { number: value },
            api::MidiControlKind::Pressure => Self::Pressure { value },
        }
    }
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct MidiReadoutProps {
    pub(crate) sample_source: SampleSource,
    #[prop_or_default]
    pub(crate) class: Classes,
}

/// [`MidiReadout`]'s own messages: the core's, and the words it is drawn in.
pub(crate) enum MidiReadoutMsg {
    Core(Msg),
    SetL10n(Phrases),
}

impl From<Msg> for MidiReadoutMsg {
    #[inline]
    fn from(msg: Msg) -> Self {
        Self::Core(msg)
    }
}

/// The fourth shape of a meter: what was last played, for a strip that carries
/// notes and so has no fader and no peak to read.
///
/// It stands in the two rows an audio strip's gain and peak readouts stand in,
/// which is what keeps everything below it in line across the desk. The words
/// are built when the message changes rather than in `view`, because the
/// samples context bumps sixty times a second and a `msg` formats and
/// allocates on every call.
pub(crate) struct MidiReadout {
    core: MeterCore,
    l10n: Phrases,
    _l10n_handle: Option<ContextHandle<Phrases>>,
    said: api::MeterMessage,
    subject: AttrValue,
    amount: AttrValue,
}

impl MidiReadout {
    /// The two rows, as the current message reads.
    fn rows(&self, message: api::MeterMessage) -> (AttrValue, AttrValue) {
        let idle = || self.l10n.text("strip-midi-idle");
        let number = |value: i32| AttrValue::from(value.to_string());

        match Said::of(message) {
            Said::Nothing => (idle().into(), idle().into()),
            Said::Note { note, velocity } => (
                AttrValue::from(api::note_name(note)),
                number(i32::from(velocity)),
            ),
            Said::Released { note } => (
                AttrValue::from(api::note_name(note)),
                self.l10n.text("strip-midi-off").into(),
            ),
            Said::Touch { note, pressure } => (
                AttrValue::from(self.l10n.msg(
                    "strip-midi-touch",
                    &crate::l10n::args([("note", api::note_name(note))]),
                )),
                number(pressure),
            ),
            Said::Control {
                number: which,
                value,
            } => (
                AttrValue::from(self.l10n.msg(
                    "strip-midi-control",
                    &crate::l10n::args([("number", which.to_string())]),
                )),
                number(value),
            ),
            Said::Bend { value } => (self.l10n.text("strip-midi-bend").into(), number(value)),
            Said::Program { number: which } => {
                (self.l10n.text("strip-midi-program").into(), number(which))
            }
            Said::Pressure { value } => {
                (self.l10n.text("strip-midi-pressure").into(), number(value))
            }
        }
    }

    /// Take up whatever is published now, answering whether the words moved.
    fn reread(&mut self, ctx: &Context<Self>) -> bool {
        let message = self.core.levels(ctx.props().sample_source.target()).message;

        if message == self.said {
            return false;
        }

        self.said = message;
        (self.subject, self.amount) = self.rows(message);
        true
    }

    /// The words again, in a language that has just changed.
    fn retranslate(&mut self) {
        (self.subject, self.amount) = self.rows(self.said);
    }
}

impl Component for MidiReadout {
    type Message = MidiReadoutMsg;
    type Properties = MidiReadoutProps;

    fn create(ctx: &Context<Self>) -> Self {
        let (l10n, _l10n_handle) =
            link_ctx::<Self, Phrases>(ctx.link(), ctx.link().callback(MidiReadoutMsg::SetL10n));

        let mut this = Self {
            core: MeterCore::create(ctx),
            l10n,
            _l10n_handle,
            said: api::MeterMessage::default(),
            subject: AttrValue::default(),
            amount: AttrValue::default(),
        };

        this.retranslate();
        this.reread(ctx);
        this
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            MidiReadoutMsg::Core(msg) => {
                self.core.update(msg);
                self.reread(ctx)
            }
            MidiReadoutMsg::SetL10n(l10n) => {
                self.l10n = l10n;
                self.retranslate();
                true
            }
        }
    }

    fn changed(&mut self, ctx: &Context<Self>, _: &Self::Properties) -> bool {
        self.reread(ctx);
        true
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        html! {
            <>
                <readout
                    class={ctx.props().class.clone()}
                    data-test="midi-event"
                    title={self.l10n.text("strip-midi-last")}
                >
                    {self.subject.clone()}
                </readout>

                <readout
                    class={ctx.props().class.clone()}
                    data-test="midi-amount"
                    title={self.l10n.text("strip-midi-amount")}
                >
                    {self.amount.clone()}
                </readout>
            </>
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Headroom, MIDI_FLOOR, PEAK_OVER_DB, SPAN, Said, Silence, above, meter_stops, midi_position,
        peak_band, reading_position,
    };
    use crate::class;
    use crate::gain;

    fn said(data: &[u8]) -> Said {
        Said::of(api::MeterMessage::of(data))
    }

    /// **A reading names what was played, not a status byte.** The strip is
    /// read by somebody mixing, so a key is a pitch and a velocity and a knob
    /// is the number it is written on the panel with.
    #[test]
    fn a_message_reads_as_what_a_player_would_call_it() {
        assert_eq!(
            said(&[0x92, 60, 96]),
            Said::Note {
                note: 60,
                velocity: 96
            }
        );

        assert_eq!(
            said(&[0xb0, 7, 100]),
            Said::Control {
                number: 7,
                value: 100
            }
        );

        assert_eq!(
            said(&[0xa0, 64, 30]),
            Said::Touch {
                note: 64,
                pressure: 30
            }
        );

        assert_eq!(said(&[0xc0, 5]), Said::Program { number: 5 });
        assert_eq!(said(&[0xd0, 40]), Said::Pressure { value: 40 });
    }

    /// **A key let go is read as let go, both ways of saying it.** A note-on at
    /// velocity zero is how a great many controllers release a key, and a strip
    /// that read it as a strike would name a key nobody is holding.
    #[test]
    fn a_key_let_go_is_read_as_let_go() {
        assert_eq!(said(&[0x80, 60, 0]), Said::Released { note: 60 });
        assert_eq!(said(&[0x80, 60, 64]), Said::Released { note: 60 });
        assert_eq!(said(&[0x90, 60, 0]), Said::Released { note: 60 });

        assert_eq!(
            said(&[0x90, 60, 1]),
            Said::Note {
                note: 60,
                velocity: 1
            }
        );
    }

    /// **A bend reads from the middle**, which is where a wheel sits at rest -
    /// a wheel nobody is touching reading fourteen bits of eight thousand is a
    /// reading about the encoding rather than about the playing.
    #[test]
    fn a_bend_reads_from_where_the_wheel_rests() {
        assert_eq!(said(&[0xe0, 0x00, 0x40]), Said::Bend { value: 0 });

        let Said::Bend { value: up } = said(&[0xe0, 0x7f, 0x7f]) else {
            panic!("a bend to the top read as something else");
        };

        let Said::Bend { value: down } = said(&[0xe0, 0x00, 0x00]) else {
            panic!("a bend to the bottom read as something else");
        };

        assert!(up > 0 && down < 0, "up {up}, down {down}");
    }

    /// **A channel nobody has played says nothing**, and so does anything with
    /// no reading on a strip.
    #[test]
    fn a_reading_with_nothing_behind_it_says_nothing() {
        assert_eq!(Said::of(api::MeterMessage::default()), Said::Nothing);
        assert_eq!(said(&[]), Said::Nothing);
        assert_eq!(said(&[0xf8]), Said::Nothing);
        assert_eq!(said(&[0x40, 0x40]), Said::Nothing);
    }

    /// **The audio arm of the MIDI branch, held to the taper it always was.**
    #[test]
    fn the_audio_mapping_is_the_fader_taper_untouched() {
        let floor = Silence::default().position();

        for gain in [0.0, 1.0e-6, 0.001, 0.01, 0.125, 0.5, 0.707, 1.0, 2.0] {
            assert_eq!(
                reading_position(gain, false, floor),
                gain::from_gain(gain, gain::FADER_STEPS) as f32,
                "an audio meter's mapping moved at a gain of {gain}"
            );
        }

        assert_ne!(
            reading_position(0.5, false, floor),
            reading_position(0.5, true, floor),
            "the MIDI and audio mappings should not agree"
        );
    }

    /// **A MIDI bar is linear in velocity, which is the whole of "no gain".**
    #[test]
    fn a_midi_bar_is_linear_in_velocity_above_its_floor() {
        for silence in Silence::ALL {
            let floor = silence.position();

            for step in 1..=16 {
                let velocity = step as f32 / 16.0;
                let drawn = above(midi_position(velocity, floor), floor);
                let want = MIDI_FLOOR + velocity * (1.0 - MIDI_FLOOR);

                assert!(
                    (drawn - want).abs() < 1e-4,
                    "velocity {velocity} drew {drawn}, wanted {want}"
                );
            }

            let half = above(midi_position(0.5, floor), floor) - MIDI_FLOOR;
            let full = above(midi_position(1.0, floor), floor) - MIDI_FLOOR;
            assert!(
                (half / full - 0.5).abs() < 1e-4,
                "half a velocity is {half}"
            );
        }
    }

    /// **The softest note is visible and silence is not**, which is one floor
    /// with one exception rather than two floors that could disagree.
    #[test]
    fn a_midi_bar_has_a_floor_that_silence_alone_is_exempt_from() {
        for silence in Silence::ALL {
            let floor = silence.position();

            let softest = above(midi_position(1.0 / 128.0, floor), floor);
            assert!(
                softest >= MIDI_FLOOR,
                "the softest message drew {softest}, under the floor"
            );

            assert_eq!(
                above(midi_position(0.0, floor), floor),
                0.0,
                "a meter with nothing on it has to be able to say so"
            );
        }
    }

    /// **A row of values has to be worth reading**, which means each label
    /// saying the level it actually sets. The deepest one is the one that can
    /// drift: its level is `api::fader::FADER_SILENCE_DB` rather than a number
    /// written here, so moving the fader's floor without moving the label would
    /// leave the setting quietly lying about itself — which is the state this
    /// row was in, with a label that said `Full` and a level of -120.
    #[test]
    fn a_floor_reads_as_the_level_it_is() {
        for floor in Silence::ALL {
            let said = floor
                .label()
                .trim_end_matches(" dB")
                .parse::<f32>()
                .unwrap_or_else(|_| panic!("{} is not a level", floor.label()));

            assert_eq!(
                said,
                floor.db(),
                "{floor:?} is labelled {} and sets {}",
                floor.label(),
                floor.db()
            );
        }
    }

    /// **Where the bands meet is the whole of what a coloured reading says**, so
    /// each threshold is asked from both sides. The browser suite runs livemix
    /// without audio and never sees a peak above silence, which leaves this the
    /// only place the question is answerable.
    #[test]
    fn a_peak_is_banded_by_where_it_landed() {
        for headroom in Headroom::ALL {
            let warn = headroom.db();

            assert_eq!(peak_band(f32::NEG_INFINITY, headroom), None);
            assert_eq!(peak_band(f32::NAN, headroom), None);
            assert_eq!(peak_band(warn - 0.1, headroom), Some(class::UNDER));

            assert_eq!(peak_band(warn, headroom), Some(class::WARN));
            assert_eq!(peak_band(PEAK_OVER_DB - 0.1, headroom), Some(class::WARN));

            assert_eq!(peak_band(PEAK_OVER_DB, headroom), Some(class::OVER));
            assert_eq!(peak_band(6.0, headroom), Some(class::OVER));
            assert_eq!(peak_band(f32::INFINITY, headroom), Some(class::OVER));
        }
    }

    /// **The scale is cut where the reading is banded.** The meter's colours and
    /// the figure beside it come off the one setting, so moving it moves both —
    /// the whole reason the stops are computed rather than drawn.
    #[test]
    fn the_scale_is_cut_where_the_bands_are() {
        let mut seen = Vec::new();

        for headroom in Headroom::ALL {
            let stops = meter_stops(headroom, Silence::default());
            assert!(stops.contains("--meter-warn:"), "{stops}");
            seen.push(stops);
        }

        seen.dedup();
        assert_eq!(seen.len(), Headroom::ALL.len());
    }

    /// **A floor is what a meter reads as nothing.**
    #[test]
    fn a_floor_is_what_a_meter_reads_as_nothing() {
        let floor = Silence::Db60.position();

        assert_eq!(
            Silence::Full.position(),
            0.0,
            "the whole travel starts at 0"
        );
        assert!(floor > 0.0, "a floor at -60 dB is above the bottom");

        let quiet = position_of(-80.0);

        assert_eq!(
            above(quiet, floor),
            0.0,
            "a floor left a signal under it lit"
        );
        assert!(
            above(quiet, Silence::Full.position()) > 0.0,
            "the whole travel is what draws a level this quiet at all"
        );

        assert_eq!(above(floor, floor), 0.0);
        assert_eq!(above(SPAN, floor), 1.0);

        let unity = f64::from(gain::UNARY) as f32;
        assert!(above(unity, floor) > 0.5);
    }

    /// Where a level stands on the fader's travel, in the units a bar is held in.
    fn position_of(db: f32) -> f32 {
        gain::from_gain(10.0f32.powf(db / 20.0), gain::FADER_STEPS) as f32
    }

    /// The stops follow the floor for the same reason the bar does.
    #[test]
    fn the_bands_are_stretched_by_the_floor() {
        let headroom = Headroom::default();

        assert_ne!(
            meter_stops(headroom, Silence::Full),
            meter_stops(headroom, Silence::Db60)
        );
    }
}
