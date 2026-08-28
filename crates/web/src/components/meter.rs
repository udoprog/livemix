//! Level meters.
//!
//! Three shapes of the same thing: [`Meter`], the vertical bar beside a fader,
//! [`LineMeter`], the horizontal bar that sits beside a name in the dense
//! matrices, and [`PeakReadout`], which is the marker's own value said as a
//! number. All read the same per-target levels and move under the same globally
//! configured ballistics (see [`MeterConfig`]).
//!
//! They are struct components rather than function ones because a meter has
//! memory: what it draws is not the level that just arrived but where its bar
//! and its marker have got to, which only exists between frames.
//!
//! # What a browser test can read
//!
//! **The suite could already find a meter and never ask what it said.** It
//! counts them and checks where they stand — `strip meters .meter`, twelve of
//! them on the shipped desk, mono against stereo, the run sitting left of the
//! fader — so selecting one was never the gap. What no test could see was the
//! two things a meter actually *is*: which mapping it reads its level through,
//! and where its bar got to.
//!
//! So `data-midi` and `data-level` are published here, and no `data-test` is:
//! `.meter` and `line-meter` already select these, and a second way to name one
//! thing is how two selectors come to disagree about what they match.
//!
//! `data-midi` is the one that has already cost something. The `midi` flag was
//! missing from two of the three views that draw a meter for as long as those
//! views existed, and every unit test passed throughout, because none of them
//! could see the page.
//!
//! **`data-level` is the bar, not the cover.** The cover is what the markup
//! actually holds, and it is the bar's *inverse*: a test reading `height: 92%`
//! off it and meaning "the bar is at eight" is an inversion nobody will
//! remember, and one that reads plausibly when it is wrong. What is published
//! is therefore the number the reading *is*, rounded to a whole percent because
//! that is the precision an assertion can survive a font metric changing under.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};

use api::{BusId, ChainHost, PluginId, PortId, SampleTarget, ValueExt};
use musli::{Decode, Encode};
use wasm_bindgen::UnwrapThrowExt;
use yew::prelude::*;

use crate::components::ballistics::{
    Attack, Ballistics, FrameClock, PeakHold, PeakMarker, Release,
};
use crate::stored::is_default;
use crate::{GlobalSamples, gain};

/// The full travel of a meter, in the knob units [`gain::from_gain`] produces.
/// Ballistics are resolved against this, so a named rate means the same here as
/// it does on the analyzer's dB scale.
const SPAN: f32 = 1000.0;

/// Stored under the database's `meters` config key. Bumped only if the shape
/// changes incompatibly; an unrecognized version falls back to the defaults
/// rather than to a half-read setting.
const METERS_VERSION: u32 = 1;

/// JSON envelope for [`MeterConfig`].
///
/// Kebab-case like every other key livemix stores. Nothing here is spelled with
/// two words yet, and the point of saying it on the type is that the first field
/// that is does not have to be noticed.
#[derive(Debug, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
struct StoredMeters {
    version: u32,
    #[musli(default, skip_encoding_if = is_default)]
    attack: Attack,
    #[musli(default, skip_encoding_if = is_default)]
    release: Release,
    #[musli(default, skip_encoding_if = is_default)]
    peak: PeakHold,
    #[musli(default, skip_encoding_if = is_default)]
    headroom: Headroom,
    #[musli(default, skip_encoding_if = is_default)]
    silence: Silence,
}

/// How every meter in the mixer behaves.
///
/// Deliberately global rather than per-target: ballistics are how you *read* a
/// meter, and a wall of meters that each moved differently could not be compared
/// at a glance, which is the only thing a wall of meters is for.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct MeterConfig {
    pub(crate) attack: Attack,
    pub(crate) release: Release,
    pub(crate) peak: PeakHold,
    /// Where a level stops reading as comfortable; see [`Headroom`]. Here beside
    /// the ballistics because it is the same kind of thing — how a meter is
    /// *read* rather than what it is reading.
    pub(crate) headroom: Headroom,
    /// Where its scale bottoms out; see [`Silence`].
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
    /// One source feeding a bus, as its own fader sees it.
    BusInput(BusId, PortId),
    /// A bus: everything the bus delivers, after its own fader.
    Bus(BusId),
    /// One of an effect's outputs, which is a channel somebody routes and so
    /// carries a level beside its name like any other.
    PluginOut(ChainHost, PluginId, u8),
}

impl SampleSource {
    /// The metering target this source reads, if any.
    ///
    /// `None` is a channel with nothing passing through it, which is what
    /// decides whether a band gets a meter at all; see [`Channel`].
    ///
    /// [`Channel`]: crate::components::Channel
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
        }
    }
}

/// Identifies plugin-output watches to the server, per component instance.
static NEXT_OUT_VIEW_ID: AtomicU32 = AtomicU32::new(1);

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct PluginOutsWatchProps {
    /// The chain host the plugin belongs to.
    pub(crate) host: ChainHost,
    /// The plugin whose output meters are on screen.
    pub(crate) plugin: PluginId,
}

pub(crate) enum PluginOutsWatchMsg {
    /// The connection the watch was registered on has been replaced.
    Reconnected,
}

/// The ask behind a plugin-output meter.
///
/// An output nothing carries on with and nothing taps is not computed at all,
/// so its meter reads the silence it is producing — until something asks. This
/// is the ask ([`api::SetPluginOutViewRequest`]): while it is mounted the
/// backend renders the named plugin's outputs, and unmounting withdraws it, so
/// the rendering costs exactly as long as a bar is drawing it.
///
/// A component rather than a call so that the ask's lifetime *is* the
/// picture's: whatever draws meters for a plugin's outputs stands one of these
/// beside them, and mounting, unmounting and the reconnect that loses the old
/// registration are all handled here once. It draws nothing.
pub(crate) struct PluginOutsWatch {
    global: crate::Global,
    _global_handle: ContextHandle<crate::Global>,
    /// Held because dropping it is how you stop hearing about reconnects.
    _connection: crate::state::Listener<()>,
    view_id: u32,
}

impl PluginOutsWatch {
    /// State the watch as the props currently aim it. The view identifier stays
    /// the same, so a re-aim moves the watch rather than leaking one.
    fn register(&self, ctx: &Context<Self>) {
        self.global
            .set_plugin_out_view(self.view_id, ctx.props().host, ctx.props().plugin);
    }
}

impl Component for PluginOutsWatch {
    type Message = PluginOutsWatchMsg;
    type Properties = PluginOutsWatchProps;

    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = ctx
            .link()
            .context::<crate::Global>(Callback::noop())
            .expect_throw("missing global");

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
            // What this registered went with the old connection, so it has to
            // be asked for again.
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
        // Sending is synchronous and the model outlives this component, exactly
        // as when an analyzer view goes.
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
    /// The bar, in knob units.
    level: f32,
    peak: PeakMarker,
    /// Which reset of this target's marker the one above is holding; see
    /// [`crate::GlobalSamples::reset_peak`]. Noticed on the next frame, which
    /// every meter is already drawing.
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
    _samples_handle: ContextHandle<GlobalSamples>,
    config: MeterConfig,
    _config_handle: ContextHandle<MeterConfig>,
    motion: RefCell<Motion>,
}

impl MeterCore {
    fn create<C>(ctx: &Context<C>) -> Self
    where
        C: Component,
        Msg: Into<C::Message>,
    {
        let (samples, _samples_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetSamples))
            .expect_throw("missing global samples");

        let (config, _config_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetConfig))
            .expect_throw("missing meter config");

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
    ///
    /// **A reading beside the channels, not one of them.** A channel may carry
    /// samples and be played into at once, so the velocity cannot go in the
    /// first channel's level: `mixer::Analysis` keeps an envelope of its own for
    /// it and publishes it as [`MeterLevels::midi`].
    ///
    /// Released by the mixer at the rate everything else on the desk is, so
    /// what falls the bar away is the same ballistics an audio bar has rather
    /// than a frame count kept here. A target nothing has ever played reads
    /// zero, which is where the bar's own floor puts it.
    fn midi_level(&self, target: Option<SampleTarget>, fallback: f32) -> f32 {
        let Some(target) = target else {
            return fallback;
        };

        self.samples.samples().borrow().get(target).midi
    }

    /// Advance one frame against `incoming` (a linear gain) and return the bar
    /// and the marker in the knob units [`gain::from_gain`] produces.
    ///
    /// **One frame is one call**: the motion is advanced by it, so a caller that
    /// asked twice would move the bar twice as fast. Every shape of meter holds
    /// a core of its own, which is what lets them ask independently and still
    /// agree — same samples, same settings, same elapsed frame.
    ///
    /// `source` is what the marker's resets are counted against, and is the
    /// only reason the level's own source is named here: a press on one readout
    /// drops the marker every shape reading that target is holding, and each of
    /// them notices by the count having moved rather than by being told.
    /// `midi` picks which of the two mappings turns the reading into a
    /// position: the fader's taper, or [`midi_position`]. It is the caller's to
    /// say for the reason [`MeterProps::midi`] is passed rather than looked up —
    /// what a target carries is fixed for its life, and this runs every frame.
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

        // The marker chases the bar rather than the raw sample, so a slowed
        // attack cannot leave the marker stranded above a bar that never got
        // there.
        let peak = peak.advance(*level, elapsed, self.config.peak, self.config.release, SPAN);

        (*level, peak)
    }

    /// The same, as percentages of the meter's travel.
    ///
    /// **The travel is the taper's, cut off at the floor.** Positions above stay
    /// in the taper's own order, so a meter is still spaced like the fader
    /// beside it and two meters compare; anything under the floor reads as
    /// nothing at all, which is what a floor is for. See [`Silence`].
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
///
/// The one place the floor is applied, so the bar, the marker and the scale's
/// own colours are cut off at the same level rather than at three.
fn above(position: f32, floor: f32) -> f32 {
    ((position - floor) / (SPAN - floor)).clamp(0.0, 1.0)
}

/// How much of its travel a MIDI meter still fills for the softest possible
/// note, as a fraction.
///
/// **The user's "a minimum so it is always visible", written as the one number
/// that produces it.** A velocity of 1 out of 127 drawn honestly is a bar a
/// pixel high on a meter this size, which is not a reading anybody can take —
/// and a desk whose softest notes are invisible is one you cannot tell from a
/// desk that is not receiving.
///
/// **A floor with no exception is a meter that can never say "nothing", so a
/// velocity of exactly zero is exempt from this and is the only thing that
/// is.** That is not a special case bolted on: it is the same reserved zero
/// the wire is built around. `mixer::strip::event_velocity` never answers zero
/// for a message that happened — the softest possible note-off comes back as
/// `1/128` — precisely so that zero can go on meaning "nothing arrived, or what
/// did has finished falling". Take the exemption away and a desk sitting idle
/// draws the same eight percent as a desk being played very softly, and the
/// decay the user asked for has no bottom to reach. See [`midi_position`],
/// which is where the exemption lives.
const MIDI_FLOOR: f32 = 0.08;

/// Where a MIDI event stands on a meter whose bottom is `floor`, in the units a
/// bar is held in. The MIDI half of [`above`]'s question, and the reason a MIDI
/// meter does not go through [`gain::from_gain`].
///
/// **No gain, in the user's own words, and this is where that is kept.** Every
/// other meter maps its level through the fader's taper, so that a bar is
/// spaced like the fader beside it and two meters compare. A velocity is not a
/// level: it is how hard a key was hit, on a scale that is linear by
/// definition and has no decibels in it. Sent through the taper, a velocity of
/// 64 would not sit halfway up — it would sit near the top, because half of a
/// linear scale is only six decibels down — and the softest third of a
/// keyboard's range would fall under the silence floor and vanish outright.
/// That is the exact opposite of the floor this applies.
///
/// **One mapping produces both the floor and the linearity**, rather than a
/// minimum applied here and a cut-off applied in [`above`] that could disagree
/// about where the bottom is. What comes back is `floor` plus a share of the
/// travel above it, so [`above`] reads it straight back out as
/// `MIDI_FLOOR..=1.0`, linear in the velocity throughout.
/// Turn one meter's reading into a position on its travel, by what the target
/// carries.
///
/// **The audio arm must stay exactly what it was.** This is the one branch in a
/// function every meter on the desk goes through, and getting it wrong would
/// not break anything visibly — every audio bar would simply sit at a slightly
/// wrong height for ever, which is the kind of fault that gets blamed on the
/// converter. It is a free function rather than two lines inside
/// [`MeterCore::advance_position`] so that a test can hold it to that; see
/// `the_audio_mapping_is_the_fader_taper_untouched`.
fn reading_position(incoming: f32, midi: bool, floor: f32) -> f32 {
    if midi {
        midi_position(incoming, floor)
    } else {
        gain::from_gain(incoming, gain::FADER_STEPS) as f32
    }
}

fn midi_position(velocity: f32, floor: f32) -> f32 {
    // **The reserved zero**: nothing arrived, or what did has finished falling.
    // The one reading allowed below the floor, and the whole reason the server
    // never sends an exact zero for a message that happened; see
    // `mixer::strip::event_velocity`. Without it the bar would rest at the
    // minimum for ever and there would be no difference between a desk at rest
    // and a desk that has just been played very softly.
    if velocity <= 0.0 {
        return 0.0;
    }

    let height = MIDI_FLOOR + velocity.clamp(0.0, 1.0) * (1.0 - MIDI_FLOOR);
    floor + (SPAN - floor) * height
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct MeterProps {
    pub(crate) sample_source: SampleSource,
    /// Which channel of the target to show. A stereo target draws one of these
    /// per side, beside the fader they share.
    ///
    /// The whole target when unsaid, summarized by its loudest channel exactly
    /// as [`LineMeter`] summarizes one: a band naming a port rather than one
    /// channel of it has one bar for however many channels there are.
    #[prop_or_default]
    pub(crate) channel: Option<usize>,
    /// Whether this reads a MIDI signal, which is drawn as one flat yellow band
    /// with no peak marker; see `.meter.midi`.
    ///
    /// Passed in rather than looked up from the source. A meter renders every
    /// frame, and what a target *carries* is fixed for its life — so asking the
    /// model per frame would be a lookup sixty times a second, per meter, to
    /// answer a question that cannot have changed.
    #[prop_or_default]
    pub(crate) midi: bool,
    /// And these too, the loudest of them all.
    ///
    /// **What a surface's meter is.** A surface is joined to as many ports as
    /// somebody gave it, and what a reader wants to know is whether *the
    /// surface* is speaking — so its bar is the loudest of its ears rather than
    /// one of them picked out. One meter, because two ports of one surface are
    /// two ears of one thing and a bar apiece would be a row that grows as
    /// somebody wires it up.
    ///
    /// Empty for everything else, which is every other meter on the desk: a
    /// strip has one source and reads it.
    #[prop_or_default]
    pub(crate) with: Rc<[SampleSource]>,
    #[prop_or_default]
    pub(crate) class: Classes,
}

/// What a meter is drawn with, merged once; see [`Meter::class`].
fn meter_class(props: &MeterProps) -> Classes {
    classes!("meter", props.midi.then_some("midi"), props.class.clone())
}

/// The vertical bar beside a fader.
pub(crate) struct Meter {
    core: MeterCore,
    /// What this meter is drawn with, merged once.
    ///
    /// **A meter renders every frame**, and its own class is the one thing on it
    /// that does not move: merging the caller's list with `meter` in `view`
    /// builds the same list sixty times a second, per meter, on a surface that
    /// has one for every channel of every strip. It is rebuilt when the
    /// properties say so, which is when it can have changed at all.
    class: Classes,
    /// Where its bands meet, for the same reason; see [`meter_stops`]. Rebuilt
    /// when the settings move it, which is the one thing that can.
    stops: AttrValue,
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

        // The loudest of the rest, where there are any; see [`MeterProps::with`].
        // The *reading* is taken from all of them and the motion is advanced
        // once, so a surface's bar decays exactly as a strip's does rather than
        // at the sum of however many ears it has.
        let level = ctx
            .props()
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

        // The cover masks the meter from the top down, so it is the inverse of
        // the bar.
        let cover = 100.0 - bar;

        html! {
            // The bar and the marker are the only things here that are new every
            // frame, because they are the only things that moved.
            //
            // `data-level` costs one small format per meter per frame, which is
            // the same order as the cover's own style beside it and is the price
            // of the reading being visible to a browser at all. Rounded on the
            // way out rather than in the caller, so the number a test reads is
            // the number this drew.
            <section
                class={&self.class}
                style={&self.stops}
                data-midi={ctx.props().midi.to_string()}
                data-channel={ctx.props().channel.map(|c| c.to_string())}
                data-level={(bar.round() as i32).to_string()}
            >
                <section class="meter-cover" style={format!("height: {cover}%")}></section>

                if let Some(peak) = peak {
                    <section class="meter-peak" style={format!("bottom: {peak}%")}></section>
                }
            </section>
        }
    }
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct LineMeterProps {
    pub(crate) target: SampleTarget,
    /// And these too, the loudest of them all; see [`MeterProps::with`], which
    /// this is the sideways copy of.
    #[prop_or_default]
    pub(crate) with: Rc<[SampleSource]>,
    /// Whether this reads a MIDI signal; see [`MeterProps::midi`], which this
    /// is the sideways copy of.
    ///
    /// **The dense matrices meter MIDI targets too**, and until this existed
    /// they drew them on the audio taper with the audio gradient — the
    /// `line-meter.midi` rule in the stylesheet had nothing that could set it.
    #[prop_or_default]
    pub(crate) midi: bool,
    /// Show one specific channel rather than the target as a whole. Used where
    /// the bar sits against a single channel, as in the patchbay.
    #[prop_or_default]
    pub(crate) channel: Option<usize>,
    #[prop_or_default]
    pub(crate) class: Classes,
}

/// The horizontal bar that sits beside a name in the routing and patchbay
/// matrices.
pub(crate) struct LineMeter {
    core: MeterCore,
    /// See [`Meter::stops`]. Held again rather than shared with it: one string
    /// is not worth a cache that outlives every meter holding it.
    stops: AttrValue,
}

impl Component for LineMeter {
    type Message = Msg;
    type Properties = LineMeterProps;

    fn create(ctx: &Context<Self>) -> Self {
        let core = MeterCore::create(ctx);

        Self {
            stops: meter_stops(core.config.headroom, core.config.silence),
            core,
        }
    }

    fn update(&mut self, _: &Context<Self>, msg: Self::Message) -> bool {
        let redraw = self.core.update(msg);
        self.stops = meter_stops(self.core.config.headroom, self.core.config.silence);
        redraw
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let levels = self.core.levels(Some(ctx.props().target));

        // A single horizontal bar has no room for a channel each, so a stereo
        // target is summarized by its loudest channel unless one was asked for.
        let level = match ctx.props().channel {
            Some(channel) => levels.channel(channel),
            None => levels.peak(),
        };

        let midi = ctx.props().midi;

        let level = match midi {
            true => self.core.midi_level(Some(ctx.props().target), level),
            false => level,
        };

        // The loudest of the rest; see [`MeterProps::with`], where the reading
        // and the single advance below it are argued.
        let level = ctx
            .props()
            .with
            .iter()
            .map(|source| source.target())
            .fold(level, |loudest, target| {
                let levels = self.core.levels(target);

                let level = match midi {
                    true => self.core.midi_level(target, levels.peak()),
                    false => levels.peak(),
                };

                loudest.max(level)
            });

        let (bar, peak) = self.core.advance(Some(ctx.props().target), level, midi);

        html! {
            <line-meter
                class={classes!(ctx.props().midi.then_some("midi"), ctx.props().class.clone())}
                style={&self.stops}
                data-midi={ctx.props().midi.to_string()}
                data-channel={ctx.props().channel.map(|c| c.to_string())}
                data-level={(bar.round() as i32).to_string()}>
                <section class="cover" style={format!("left: {bar}%; right: 0px;")}></section>

                if let Some(peak) = peak {
                    <section class="peak" style={format!("left: {peak}%")}></section>
                }
            </line-meter>
        }
    }
}

/// Where a reading stops being over, in decibels: zero, because that is where
/// the samples stop fitting and is not a matter of taste.
///
/// The *other* boundary is: see [`Headroom`].
const PEAK_OVER_DB: f32 = 0.0;

/// How much room a desk is mixed with under full scale, and so where a level
/// stops reading as comfortable.
///
/// **Two numbers and no gradient.** A meter's own scale is a picture of a
/// continuum, and the reading beside it is the one thing that has to be legible
/// without being looked at: it is either fine, close, or over.
///
/// Eighteen decibels is the usual answer and the one livemix comes up with, but
/// it is a *convention* rather than a fact about the signal — a broadcast desk
/// is run to -20, a loud stage mix to -12 — which is what makes it a setting.
/// It is one setting for the whole application, like the ballistics beside it
/// and for the same reason: what a meter is read by is comparison, and two of
/// them banded differently could not be compared at a glance.
///
/// A run of named answers rather than a number to type, because these are the
/// conventions and a headroom of -17 is nobody's.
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
///
/// **A meter's floor, not a fader's.** The fader's own travel runs to
/// `api::fader::FADER_SILENCE_DB` and stays there: what it is for is *setting* a
/// level, and a fade has to reach silence. A meter is for *reading* one, and
/// what a floor decides is where it reads as **nothing** — so a noise floor and
/// the room tone under it stop lighting a sliver of every meter on the desk.
///
/// It gives a little length back as well, and only a little: the taper spends
/// its bottom seven per cent on everything under -60 dB, so what is above is
/// stretched by a hair. The bar reading empty is the point; the room is a side
/// effect of it.
///
/// The default is the whole travel, which is where every meter has always
/// bottomed out: a setting that changed what livemix looks like before anybody
/// touched it would be a redesign wearing a setting's clothes.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub(crate) enum Silence {
    Db60,
    Db72,
    Db84,
    Db96,
    /// The whole of the fader's travel, which bottoms out at
    /// `api::fader::FADER_SILENCE_DB` — so this reads `-144 dB`, and the ladder
    /// is five values rather than four and a word.
    ///
    /// **The label is the number, not the idea.** It read `Full`, which is what
    /// this *is* — the whole travel — and which is exactly why nobody could tell
    /// what it came to without pressing it. A word among four values is a word
    /// that has to be tried. The variant keeps the name because the name is
    /// still true, and because it is the spelling this setting is stored under.
    ///
    /// Where the number itself comes from, and why it is the format's floor
    /// rather than a converter's, is `api::fader::FADER_SILENCE_DB`.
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
            // The bottom of the travel *is* zero, and asking the taper for it
            // would go through a `-inf` on the way.
            Self::Full => 0.0,
            other => gain::from_gain(10.0f32.powf(other.db() / 20.0), gain::FADER_STEPS) as f32,
        }
    }

    /// What the button reads; see [`Headroom::label`].
    ///
    /// **Every answer is a value, this one included**, which it was not: the
    /// deepest read `Full`, and a word among four numbers is one that has to be
    /// pressed to find out what it means. See [`Silence::Full`].
    ///
    /// These are written out rather than formatted from [`Silence::db`] because
    /// they are `&'static str` and a label is a fixed string everywhere else
    /// here. `a_floor_reads_as_the_level_it_is` is what holds the two together.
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
///
/// **The scale is drawn from the numbers the reading is banded by.** It used to
/// be `levels.svg`, whose colours changed at exactly −18 dB and unity — which
/// was true, and was a fact nothing checked and nothing would have said had
/// either constant moved. The bar's own position comes off the same taper, so
/// the colour under the bar and the figure beside it are one answer.
///
/// **Held by whoever draws a meter, not here.** A meter renders sixty times a
/// second and this is the same string every time, so it is built once and cloned
/// after — but by the component, beside the class it already keeps that way. A
/// cache of its own would be one string shared by every meter in the
/// application, which saves three allocations and buys a second place to reason
/// about lifetime for it.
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
///
/// A function so it can be *asked*: the browser suite runs livemix without audio
/// and so never sees a peak above silence, which leaves the one thing this is
/// for — where the bands meet — with nowhere else to be checked.
fn peak_band(db: f32, headroom: Headroom) -> &'static str {
    if db >= PEAK_OVER_DB {
        "over"
    } else if db >= headroom.db() {
        "warn"
    } else {
        // Silence is `-inf`, which lands here by the same comparison everything
        // else does rather than by a case of its own.
        "under"
    }
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct PeakReadoutProps {
    pub(crate) sample_source: SampleSource,
    /// Dimmed on a strip with nothing passing through it, exactly as the meter
    /// beside it is: this is that meter's marker said as a number, and a reading
    /// is kept where a control would be removed.
    #[prop_or_default]
    pub(crate) class: Classes,
    /// What this reading is, in words, since the number carries no unit.
    ///
    /// Handed down rather than looked up here: this renders on every meter
    /// frame, and taking the language as a context would be one more thing to
    /// re-read sixty times a second for an answer that changes when somebody
    /// switches languages.
    pub(crate) title: AttrValue,
}

/// The third shape of a meter: the marker's own value, in decibels.
///
/// **The number the white line is at**, standing beside the fader's position so
/// the two questions a strip is read for — where it has been pushed, and how
/// loud that came out — are answered on one line.
///
/// A component of its own rather than a number the strip works out, for the
/// reason [`Meter`] is one: the marker is *ballistics*, and where it has got to
/// only exists between frames. Its core is a core of its own and holds a motion
/// of its own, which agrees with the bar beside it because both are fed the same
/// samples under the same settings on the same frames — and which is what keeps
/// a strip from re-rendering sixty times a second to carry a number it does not
/// otherwise read.
pub(crate) struct PeakReadout {
    core: MeterCore,
    /// Built once, because it carries nothing: this renders on every meter
    /// frame, and a callback made in `view` would be a new one sixty times a
    /// second for a press that is always the same press.
    onclick: Callback<MouseEvent>,
}

/// [`PeakReadout`]'s own messages: the core's, and the one press it has.
///
/// A wrapper rather than a variant added to [`Msg`], which the other two shapes
/// share and neither of which has anything to reset — [`MeterCore::create`]
/// already asks only that the core's messages convert *into* the component's,
/// which is exactly this.
pub(crate) enum PeakMsg {
    Core(Msg),
    /// Drop the marker, here and in every other meter reading this target.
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
                // **The target's, not this readout's.** A held peak belongs to
                // what was measured, and the number here and the line floating
                // in the meter beside it are that one reading drawn twice; a
                // reset that cleared only what was pressed would leave the two
                // disagreeing.
                if let Some(target) = ctx.props().sample_source.target() {
                    self.core.samples.reset_peak(target);
                }

                // Nothing to redraw *for*: the marker is read on the next frame,
                // which this is already drawing.
                false
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let source = ctx.props().sample_source.target();
        let levels = self.core.levels(source);

        // The loudest channel, which is what the marker beside a stereo fader
        // reads: a strip has one of these and two meters.
        // Audio: a readout is the marker said as a number, and a MIDI meter has
        // no marker — the strip only draws this where there is a fader, which is
        // where there is no MIDI. See `.meter.midi` for why the marker goes.
        let (_, peak) = self.core.advance_position(source, levels.peak(), false);

        // No marker is nothing having been loud enough to leave one, which reads
        // as silence rather than as a blank: the band beside it is a reading and
        // a reading that sometimes is not there is one you have to look twice at.
        let gain = peak
            .map(|knob| gain::to_gain(knob.round().max(0.0) as u32, gain::FADER_STEPS))
            .unwrap_or(0.0);

        let band = peak_band(gain::db(gain), self.core.config.headroom);

        html! {
            <readout
                class={classes!("clickable", band, ctx.props().class.clone())}
                data-test="peak"
                title={ctx.props().title.clone()}
                onclick={&self.onclick}
            >
                {gain::to_db(gain).to_string()}
            </readout>
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Headroom, MIDI_FLOOR, PEAK_OVER_DB, SPAN, Silence, above, meter_stops, midi_position,
        peak_band, reading_position,
    };
    use crate::gain;

    /// **The audio arm of the MIDI branch, held to the taper it always was.**
    ///
    /// [`reading_position`] is one branch inside the function every meter on the
    /// desk goes through, and a MIDI bypass that leaked into the audio arm would
    /// be silent: every bar would sit at a slightly wrong height and go on
    /// moving, which is a fault nobody reports and everybody blames on something
    /// else. So the audio answer is asserted to be `gain::from_gain` exactly —
    /// bit for bit, not nearly — across the travel.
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

        // And the two arms really are different arms: if they ever agreed, the
        // test above would be passing for the wrong reason.
        assert_ne!(
            reading_position(0.5, false, floor),
            reading_position(0.5, true, floor),
            "the MIDI and audio mappings should not agree"
        );
    }

    /// **A MIDI bar is linear in velocity, which is the whole of "no gain".**
    ///
    /// Read back out through [`above`], because that is what the view draws: the
    /// two together have to come to a straight line from the floor to the top,
    /// or the taper this was written to escape has crept back in somewhere.
    #[test]
    fn a_midi_bar_is_linear_in_velocity_above_its_floor() {
        for silence in Silence::ALL {
            let floor = silence.position();

            // From one rather than zero: a velocity of zero is the reserved
            // exemption and is deliberately *not* on this line. It is the
            // subject of the test below.
            for step in 1..=16 {
                let velocity = step as f32 / 16.0;
                let drawn = above(midi_position(velocity, floor), floor);
                let want = MIDI_FLOOR + velocity * (1.0 - MIDI_FLOOR);

                assert!(
                    (drawn - want).abs() < 1e-4,
                    "velocity {velocity} drew {drawn}, wanted {want}"
                );
            }

            // Half as hard is half as tall, on the part of the bar that is the
            // reading rather than the floor. The taper would put it near the top.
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

            // The softest thing the wire can carry: a note-off, which
            // `event_velocity` sends as `1/128`.
            let softest = above(midi_position(1.0 / 128.0, floor), floor);
            assert!(
                softest >= MIDI_FLOOR,
                "the softest message drew {softest}, under the floor"
            );

            // And nothing at all draws nothing at all. Without this the bar
            // would rest at `MIDI_FLOOR` for ever and a desk at rest would look
            // like a desk being played very softly.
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
    ///
    /// Asked of every answer rather than that one, because a test naming the
    /// awkward case is a test that stops covering the others the moment one of
    /// them is edited.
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
    ///
    /// Asked of *every* headroom, because that boundary is a setting now and a
    /// test naming one answer would be a test of the default.
    #[test]
    fn a_peak_is_banded_by_where_it_landed() {
        for headroom in Headroom::ALL {
            let warn = headroom.db();

            assert_eq!(peak_band(f32::NEG_INFINITY, headroom), "under");
            assert_eq!(peak_band(warn - 0.1, headroom), "under");

            // The named thresholds are the *start* of their band, which is what
            // "orange starts at -18" means: at exactly -18 it is already orange.
            assert_eq!(peak_band(warn, headroom), "warn");
            assert_eq!(peak_band(PEAK_OVER_DB - 0.1, headroom), "warn");

            assert_eq!(peak_band(PEAK_OVER_DB, headroom), "over");
            assert_eq!(peak_band(6.0, headroom), "over");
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

        // Each answer cuts the ladder somewhere else, or the setting would be
        // one the meter did not follow.
        seen.dedup();
        assert_eq!(seen.len(), Headroom::ALL.len());
    }

    /// **A floor is what a meter reads as nothing.**
    ///
    /// That, rather than the room it gives back: the taper spends only its
    /// bottom seven per cent on everything under -60 dB, so cutting it off
    /// stretches what is above by a hair and no more. What it does do is decide
    /// where a meter reads *empty* — room tone and a noise floor stop lighting a
    /// sliver of every meter on the desk, which is the thing a floor is for.
    #[test]
    fn a_floor_is_what_a_meter_reads_as_nothing() {
        let floor = Silence::Db60.position();

        assert_eq!(
            Silence::Full.position(),
            0.0,
            "the whole travel starts at 0"
        );
        assert!(floor > 0.0, "a floor at -60 dB is above the bottom");

        // A level well under the floor, which the whole travel still draws.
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

        // The floor itself is the bottom rather than somewhere the bar can still
        // fall below, and the top of the travel is still the top.
        assert_eq!(above(floor, floor), 0.0);
        assert_eq!(above(SPAN, floor), 1.0);

        // Unity is still unity: a floor moves where the bottom is, not what a
        // level means.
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
