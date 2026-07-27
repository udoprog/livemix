//! The per-target channel strip: the gains a signal passes through, and the
//! metering and analysis taken from it.
//!
//! Every one of these mirrors a lock-free cell owned by shared state and is
//! polled once per cycle rather than reacted to per change, so a knob drag
//! never contends with the audio thread.

use std::sync::Arc;

use api::{Insertion, MAX_CHANNELS, MeterLevels};

use crate::audio_math as math;
use crate::gain_smoother::GainSmoother;
use crate::meter::PeakMeter;
use crate::shared::{AtomicMeter, AtomicSpectrum, AtomicState, AtomicValue, State};
use crate::spectrum::{SpectrumConfig, SpectrumEngine, SpectrumRing};

/// Gain, mute and solo for a single target, mirrored from shared state.
///
/// The lock-free `control` handle is polled once per process cycle rather than
/// reacted to per change, so a fast gain-knob drag never contends on the shared
/// `ports`/`buses` lock or wakes this backend: only the latest value is
/// observed and the smoother ramps towards it, avoiding clicks.
///
/// Mute is not a separate switch over that gain but the gain's target while it
/// is engaged, so muting and unmuting are ordinary fader moves and ramp like
/// one. `mute` itself is kept only to tell a fader that is *at* zero from one
/// that has been *muted* to zero, which is the difference between a level and a
/// guarantee. See [`Dynamics::is_muted`].
///
/// A DCA is folded in here rather than being a stage of its own, which is what a
/// DCA *is*: not something the signal passes through, but something that moves
/// this fader. Its gain multiplies into the same smoothed target, so a DCA move
/// ramps exactly as a fader move does; its mute and its solo are read as this
/// strip's own, so nothing downstream has to know a DCA exists.
#[derive(Default, Clone)]
pub(crate) struct Dynamics {
    pub(crate) gain: GainSmoother,
    /// Whether this strip is muted, by its own switch or by any DCA riding it.
    pub(crate) mute: bool,
    /// Whether this strip is soloed, by its own switch or by any DCA riding it.
    pub(crate) solo: bool,
    pub(crate) control: Option<Arc<AtomicState>>,
    /// The DCAs riding this strip.
    ///
    /// Rebuilt on the control plane whenever an assignment changes, so the cycle
    /// costs one relaxed load per DCA and never touches the allocator. Almost
    /// always empty, and a strip under one DCA is the common case beyond that.
    pub(crate) dcas: Vec<Arc<AtomicState>>,
}

impl Dynamics {
    /// The gain this fader is heading for: its own, or silence while muted.
    ///
    /// Mute is the fader's *target* rather than a branch over its output. A
    /// mute that stepped the gain to zero at a block boundary is the same
    /// discontinuity as an unsmoothed fader move, and clicks for the same
    /// reason, so it goes through the same smoother, and every consumer that
    /// already interpolates the fader across the block fades through a mute
    /// without knowing mute exists.
    #[inline]
    pub(crate) fn target(gain: f32, mute: bool) -> f32 {
        if mute { 0.0 } else { gain }
    }

    /// This strip's own state, folded together with every DCA riding it: the
    /// gain to head for, and whether it counts as muted and as soloed.
    ///
    /// A DCA's gain multiplies, so several riding one strip compose the way
    /// stacked faders do. Its mute and solo are `or`ed rather than multiplied,
    /// because both are statements about the strip rather than levels: a DCA
    /// mute silences what is under it whatever those strips say, and soloing a
    /// DCA is soloing each of them.
    #[inline]
    fn fold(&self, state: State) -> (f32, bool, bool) {
        let mut gain = Self::target(state.gain, state.mute);
        let mut mute = state.mute;
        let mut solo = state.solo;

        for dca in &self.dcas {
            let d = dca.load();
            gain *= Self::target(d.gain, d.mute);
            mute |= d.mute;
            solo |= d.solo;
        }

        (gain, mute, solo)
    }

    /// Pull the latest control state and advance the smoother by the wall-clock
    /// time of a single process cycle.
    #[inline]
    pub(crate) fn advance(&mut self, cycle_nanos: u64, smoothing_alpha: f32) {
        if let Some(control) = &self.control {
            let (gain, mute, solo) = self.fold(control.load());
            self.gain.set_target(gain);
            self.mute = mute;
            self.solo = solo;
        }

        self.gain
            .advance_with_default_alpha(cycle_nanos, smoothing_alpha);
    }

    /// Adopt the set of DCAs riding this strip.
    ///
    /// Runs on the control plane, where an allocation is free, and answers
    /// whether anything actually changed so a reconcile that restates the same
    /// membership does not churn the vector. The smoother is left alone: the
    /// next cycle folds the new set in and ramps to it, so putting a strip under
    /// a DCA that is pulled down fades rather than steps.
    pub(crate) fn set_dcas(&mut self, dcas: &[Arc<AtomicState>]) -> bool {
        if self.dcas.len() == dcas.len()
            && self.dcas.iter().zip(dcas).all(|(a, b)| Arc::ptr_eq(a, b))
        {
            return false;
        }

        self.dcas.clear();
        self.dcas.extend(dcas.iter().cloned());
        true
    }

    /// The gain at the start and at the end of the current block, mute
    /// included.
    #[inline]
    pub(crate) fn ramp(&self) -> (f32, f32) {
        (self.gain.previous(), self.gain.current())
    }

    /// Whether this target is muted *and* has finished fading down to it.
    ///
    /// This is the point at which the mute is complete rather than under way:
    /// what the fader feeds can be skipped outright rather than multiplied by
    /// zero, and what has already been produced from it can be replaced with
    /// silence outright.
    ///
    /// A mute that is still fading deliberately does not qualify, because
    /// dropping it part-way through would reintroduce the very step the fade
    /// exists to avoid. Neither does a fader merely resting at zero, which is a
    /// level rather than a mute and leaves a pre-fader tap reading as it
    /// should.
    #[inline]
    pub(crate) fn is_muted(&self) -> bool {
        self.mute && self.gain.previous() == 0.0 && self.gain.current() == 0.0
    }

    /// Adopt the shared control handle and the state published alongside it. A
    /// freshly seen target snaps to its gain, an existing one ramps to it.
    ///
    /// The DCAs riding this strip are already in place by the time this runs
    /// (see [`Dynamics::set_dcas`]), so what a fresh target snaps to is where it
    /// actually belongs rather than where its own fader alone would put it.
    pub(crate) fn attach(&mut self, control: &Arc<AtomicState>, state: State, snap: bool) {
        // A target seen for the first time is already muted or not; there is no
        // previous signal for a fade to be continuous with, so it starts where
        // it belongs.
        let (target, mute, solo) = self.fold(state);

        if snap {
            self.gain.reset(target);
        } else {
            self.gain.set_target(target);
        }

        self.control = Some(control.clone());
        self.mute = mute;
        self.solo = solo;
    }
}

/// The input trim of a port, mirrored from shared state.
///
/// Trim is polled from its own lock-free cell once per cycle, exactly like
/// [`Dynamics`], and ramped by the same smoother so a knob drag never clicks.
#[derive(Default, Clone)]
pub(crate) struct Trim {
    pub(crate) gain: GainSmoother,
    pub(crate) control: Option<Arc<AtomicValue>>,
}

impl Trim {
    /// Pull the latest trim and advance the smoother by one process cycle.
    #[inline]
    pub(crate) fn advance(&mut self, cycle_nanos: u64, smoothing_alpha: f32) {
        if let Some(control) = &self.control {
            self.gain.set_target(control.load());
        }

        self.gain
            .advance_with_default_alpha(cycle_nanos, smoothing_alpha);
    }

    /// The trim at the start and at the end of the current block.
    #[inline]
    pub(crate) fn ramp(&self) -> (f32, f32) {
        (self.gain.previous(), self.gain.current())
    }

    /// Adopt the shared trim cell and the value published alongside it. A
    /// freshly seen port snaps to its trim, an existing one ramps to it.
    pub(crate) fn attach(&mut self, control: &Arc<AtomicValue>, trim: f32, snap: bool) {
        if snap {
            self.gain.reset(trim);
        } else {
            self.gain.set_target(trim);
        }

        self.control = Some(control.clone());
    }
}

/// The balance of a stereo target, mirrored from shared state.
///
/// Polled and ramped exactly like a [`Trim`], but its neutral is the centre
/// rather than unity, and what it yields is a gain per channel rather than one
/// gain for the whole signal.
#[derive(Clone)]
pub(crate) struct Balance {
    pub(crate) value: GainSmoother,
    pub(crate) control: Option<Arc<AtomicValue>>,
}

impl Default for Balance {
    #[inline]
    fn default() -> Self {
        Self {
            value: GainSmoother::new(0.0),
            control: None,
        }
    }
}

impl Balance {
    /// Pull the latest balance and advance the smoother by one process cycle.
    #[inline]
    pub(crate) fn advance(&mut self, cycle_nanos: u64, smoothing_alpha: f32) {
        if let Some(control) = &self.control {
            self.value.set_target(control.load());
        }

        self.value
            .advance_with_default_alpha(cycle_nanos, smoothing_alpha);
    }

    /// The gain this balance applies to `channel` at the start and at the end of
    /// the current block. A signal narrower than a stereo pair has no sides to
    /// balance, so it passes through untouched.
    #[inline]
    pub(crate) fn ramp(&self, channel: usize, channels: usize) -> (f32, f32) {
        if channels < 2 {
            return (1.0, 1.0);
        }

        (
            api::balance_gain(self.value.previous(), channel),
            api::balance_gain(self.value.current(), channel),
        )
    }

    /// Adopt the shared balance cell and the value published alongside it. A
    /// freshly seen target snaps to its balance, an existing one ramps to it.
    pub(crate) fn attach(&mut self, control: &Arc<AtomicValue>, balance: f32, snap: bool) {
        if snap {
            self.value.reset(balance);
        } else {
            self.value.set_target(balance);
        }

        self.control = Some(control.clone());
    }
}

/// Peak metering and optional frequency-domain analysis of a single signal.
///
/// A stereo target is metered and analyzed a channel at a time, which is what
/// the mixer shows as a pair of meters beside one fader, and what the RTA draws
/// as a trace per side.
#[derive(Default, Clone)]
pub(crate) struct Analysis {
    /// Peak-meter envelope per channel, advanced inline while processing. A mono
    /// target only ever attacks the first, leaving the second at silence.
    pub(crate) meters: [PeakMeter; MAX_CHANNELS],
    /// Lock-free cell the meter levels are published to for the UI.
    pub(crate) meter_cell: Option<Arc<AtomicMeter>>,
    /// Where the meter and the analyzer tap their signal.
    pub(crate) insertion: Insertion,
    /// Whether the target's persistent RTA toggle is enabled.
    pub(crate) configured: bool,
    /// Whether at least one transient analyzer view currently needs this target.
    pub(crate) requested: bool,
    /// Fractional-octave filter bank per channel, advanced when analysis is
    /// enabled.
    pub(crate) rings: [SpectrumRing; MAX_CHANNELS],
    /// How many channels were fed this cycle.
    ///
    /// Recounted every cycle rather than configured, so a target that changes
    /// layout, or stops being processed at all, publishes exactly the channels
    /// it actually produced, with no separate plumbing to keep in step.
    pub(crate) channels: usize,
    /// How many channels the analyzer last saw audio on, which is how many it
    /// runs down to silence when the signal stops. Zero once it has finished
    /// doing so, which is what makes an idle target cost nothing.
    pub(crate) idle_channels: usize,
    /// Whether this cycle's samples were the silence injected by
    /// [`Analysis::idle`] rather than real audio.
    pub(crate) idling: bool,
    /// Lock-free cell the spectrum magnitudes are published to for the UI.
    pub(crate) cell: Option<Arc<AtomicSpectrum>>,
}

impl Analysis {
    #[inline]
    pub(crate) fn enabled(&self) -> bool {
        self.configured || self.requested
    }

    /// Provision analyzer state on the control plane before it can be fed.
    pub(crate) fn reserve_spectrum(&mut self) {
        for ring in &mut self.rings {
            ring.reserve();
        }
    }

    pub(crate) fn set_requested(&mut self, requested: bool) {
        if requested {
            self.reserve_spectrum();
        }

        self.requested = requested;
    }

    /// Release every channel's meter over the elapsed cycle, before this cycle's
    /// peak is folded in during processing.
    #[inline]
    pub(crate) fn decay(&mut self, multiplier: f32) {
        if self.meter_cell.is_none() && self.idle_channels == 0 {
            self.channels = 0;
            self.idling = false;
            return;
        }

        for meter in &mut self.meters {
            meter.decay_by(multiplier);
        }

        self.channels = 0;
        self.idling = false;
    }

    /// Whether this tap sits at the point `at` in the signal flow.
    ///
    /// A host offers each of its four points in turn and feeds the one that
    /// answers here, so a stage the tap is not at costs a comparison. Two points
    /// that a host cannot tell apart (either side of a chain that is empty)
    /// are the same block, so a tap at either reads the same signal without
    /// needing a fallback.
    #[inline]
    pub(crate) fn taps(&self, at: Insertion) -> bool {
        self.insertion.is_post_fader() == at.is_post_fader()
            && self.insertion.has_effects() == at.has_effects()
    }

    /// The scale this tap applies, given the fader `gain` of the signal being
    /// tapped: a post-fader tap includes the fader, a pre-fader tap does not.
    ///
    /// Used where the faded signal is never written anywhere and the tap has to
    /// account for the fader itself: a peak and a filter bank are both linear
    /// in the signal, so scaling as they accumulate is exact.
    #[inline]
    pub(crate) fn tap(&self, gain: f32) -> f32 {
        if self.insertion.is_post_fader() {
            gain.abs()
        } else {
            1.0
        }
    }

    /// Fold `block`, channel `channel` of the signal scaled by `scale`, into
    /// that channel's meter and, when analysis is enabled, into that channel's
    /// analysis window.
    ///
    /// A peak scales linearly (`peak(x * g) == peak(x) * |g|`) and the ring
    /// applies the scale as it accumulates, so a scaled copy of the block is
    /// never materialized.
    pub(crate) fn feed(
        &mut self,
        channel: usize,
        block: &[f32],
        scale: f32,
        config: &SpectrumConfig,
    ) {
        self.feed_meter(channel, block, scale);

        if self.enabled()
            && let Some(ring) = self.rings.get_mut(channel)
        {
            if scale == 1.0 {
                ring.push(block, config);
            } else {
                ring.push_scaled(block, scale, config);
            }

            self.idle_channels = self.idle_channels.max(channel + 1);
        }
    }

    /// Advance the analyzer over a cycle that fed it nothing.
    ///
    /// A target stops being fed for all sorts of ordinary reasons: an input
    /// that lost its format, a route whose source went muted, a bus whose only
    /// destination was busy. Its filter bank would then hold whatever was
    /// playing at the time indefinitely, so the UI would show a spectrum frozen
    /// on a signal that stopped. Running the same number of samples of silence
    /// through it instead lets it fall to the floor exactly as it would have if
    /// the signal had simply gone quiet, and once it is there [`Analysis::compute`]
    /// stops it, so an idle target settles back to costing nothing.
    pub(crate) fn idle(&mut self, duration: usize, config: &SpectrumConfig) {
        if !self.enabled() || self.channels != 0 || self.idle_channels == 0 {
            return;
        }

        for channel in 0..self.idle_channels.min(MAX_CHANNELS) {
            let Some(ring) = self.rings.get_mut(channel) else {
                break;
            };

            ring.push_silence(duration, config);
        }

        self.channels = self.idle_channels;
        self.idling = true;
    }

    /// Fold `block` into the channel's meter, leaving the analysis window alone.
    ///
    /// The meter half of [`Analysis::feed`], which is all a target that has
    /// analysis disabled pays for.
    pub(crate) fn feed_meter(&mut self, channel: usize, block: &[f32], scale: f32) {
        let Some(meter) = self.meters.get_mut(channel) else {
            return;
        };

        let peak = math::peak_abs(block);
        meter.attack(peak * scale);

        self.channels = self.channels.max(channel + 1);
    }

    /// Publish the current meter levels to their shared cell for the UI.
    #[inline]
    pub(crate) fn publish(&self) {
        if let Some(cell) = &self.meter_cell {
            cell.store(MeterLevels {
                left: self.meters[0].level(),
                right: self.meters[1].level(),
            });
        }
    }

    /// Publish every channel whose logarithmic filter bank has advanced by a
    /// full hop. Costs nothing when analysis is disabled.
    ///
    /// The channels are fed the same number of samples each cycle, so they come
    /// ready together; a channel that is not is simply left out of the count
    /// rather than publishing a window that is not full yet.
    pub(crate) fn compute(&mut self, engine: &mut SpectrumEngine) {
        if !self.enabled() {
            return;
        }

        let mut ready = 0;

        for channel in 0..self.channels.min(MAX_CHANNELS) {
            let Some(ring) = self.rings.get_mut(channel) else {
                break;
            };

            if !ring.take_ready() {
                break;
            }

            engine.analyze(ring, channel);
            ready = channel + 1;
        }

        if ready == 0 {
            return;
        }

        if let Some(cell) = &self.cell {
            cell.store(engine.mags(ready), ready, engine.bands());
        }

        // A target that has been running down to silence has now published a
        // frame at the floor. There is nothing below it to decay to, so it stops
        // being advanced until real audio reaches it again.
        if self.idling && self.rings.iter().take(ready).all(SpectrumRing::is_silent) {
            self.idle_channels = 0;
        }
    }

    /// Adopt the shared cells and settings published for this target.
    pub(crate) fn attach(
        &mut self,
        meter: &Arc<AtomicMeter>,
        spectrum: &Arc<AtomicSpectrum>,
        insertion: Insertion,
        analyze: bool,
    ) {
        self.meter_cell = Some(meter.clone());
        self.cell = Some(spectrum.clone());
        self.insertion = insertion;
        self.configured = analyze;

        if analyze {
            self.reserve_spectrum();
        }
    }

    pub(crate) fn clear(&mut self) {
        self.meters = [PeakMeter::default(); MAX_CHANNELS];
        self.meter_cell = None;
        self.insertion = Insertion::PostFaderEffects;
        self.configured = false;
        self.requested = false;

        for ring in &mut self.rings {
            ring.reset();
        }

        self.channels = 0;
        self.idle_channels = 0;
        self.idling = false;
        self.cell = None;
    }
}
