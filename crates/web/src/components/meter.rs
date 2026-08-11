//! Level meters.
//!
//! Two shapes of the same thing: [`Meter`], the vertical bar beside a fader, and
//! [`LineMeter`], the horizontal bar that sits beside a name in the dense
//! matrices. Both read the same per-target levels, both move under the same
//! globally configured ballistics (see [`MeterConfig`]), and both carry a peak
//! marker.
//!
//! They are struct components rather than function ones because a meter has
//! memory: what it draws is not the level that just arrived but where its bar
//! and its marker have got to, which only exists between frames.

use std::cell::RefCell;

use api::{BusId, PortId, SampleTarget};
use serde::{Deserialize, Serialize};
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
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
struct StoredMeters {
    version: u32,
    #[serde(default, skip_serializing_if = "is_default")]
    attack: Attack,
    #[serde(default, skip_serializing_if = "is_default")]
    release: Release,
    #[serde(default, skip_serializing_if = "is_default")]
    peak: PeakHold,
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
    pub(crate) fn decode(payload: &str) -> Option<Self> {
        let stored: StoredMeters = serde_json::from_str(payload).ok()?;

        if stored.version != METERS_VERSION {
            return None;
        }

        Some(Self {
            attack: stored.attack,
            release: stored.release,
            peak: stored.peak,
        })
    }

    pub(crate) fn encode(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(&StoredMeters {
            version: METERS_VERSION,
            attack: self.attack,
            release: self.release,
            peak: self.peak,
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
        }
    }
}

/// One meter's memory: where its bar and its marker have got to.
#[derive(Default)]
struct Motion {
    clock: FrameClock,
    /// The bar, in knob units.
    level: f32,
    peak: PeakMarker,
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

    /// Advance one frame against `incoming` (a linear gain) and return the bar
    /// and the marker as percentages of the meter's travel.
    fn advance(&self, incoming: f32) -> (f32, Option<f32>) {
        let target = gain::from_gain(incoming, gain::FADER_STEPS) as f32;

        let mut motion = self.motion.borrow_mut();
        let Motion { clock, level, peak } = &mut *motion;

        let elapsed = clock.tick();
        *level = self
            .config
            .ballistics()
            .advance(*level, target, elapsed, SPAN);

        // The marker chases the bar rather than the raw sample, so a slowed
        // attack cannot leave the marker stranded above a bar that never got
        // there.
        let peak = peak.advance(*level, elapsed, self.config.peak, self.config.release, SPAN);

        let percent = |value: f32| (value / SPAN * 100.0).clamp(0.0, 100.0);
        (percent(*level), peak.map(percent))
    }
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
    #[prop_or_default]
    pub(crate) class: Classes,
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
}

impl Component for Meter {
    type Message = Msg;
    type Properties = MeterProps;

    fn create(ctx: &Context<Self>) -> Self {
        Self {
            core: MeterCore::create(ctx),
            class: classes!("meter", ctx.props().class.clone()),
        }
    }

    fn update(&mut self, _: &Context<Self>, msg: Self::Message) -> bool {
        self.core.update(msg)
    }

    fn changed(&mut self, ctx: &Context<Self>, old: &Self::Properties) -> bool {
        if ctx.props().class != old.class {
            self.class = classes!("meter", ctx.props().class.clone());
        }

        true
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let levels = self.core.levels(ctx.props().sample_source.target());

        let level = match ctx.props().channel {
            Some(channel) => levels.channel(channel),
            None => levels.peak(),
        };

        let (bar, peak) = self.core.advance(level);

        // The cover masks the meter from the top down, so it is the inverse of
        // the bar.
        let cover = 100.0 - bar;

        html! {
            // The bar and the marker are the only things here that are new every
            // frame, because they are the only things that moved.
            <section class={&self.class}>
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
}

impl Component for LineMeter {
    type Message = Msg;
    type Properties = LineMeterProps;

    fn create(ctx: &Context<Self>) -> Self {
        Self {
            core: MeterCore::create(ctx),
        }
    }

    fn update(&mut self, _: &Context<Self>, msg: Self::Message) -> bool {
        self.core.update(msg)
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let levels = self.core.levels(Some(ctx.props().target));

        // A single horizontal bar has no room for a channel each, so a stereo
        // target is summarized by its loudest channel unless one was asked for.
        let level = match ctx.props().channel {
            Some(channel) => levels.channel(channel),
            None => levels.peak(),
        };

        let (bar, peak) = self.core.advance(level);

        html! {
            <line-meter class={&ctx.props().class}>
                <section class="cover" style={format!("left: {bar}%; right: 0px;")}></section>

                if let Some(peak) = peak {
                    <section class="peak" style={format!("left: {peak}%")}></section>
                }
            </line-meter>
        }
    }
}
