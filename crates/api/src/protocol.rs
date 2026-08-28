//! The vocabulary two protocols are spoken in: every request a browser makes,
//! every event the desk broadcasts, and the bodies and responses that go with
//! them.
//!
//! **Split out of `lib.rs` because it was most of it.** These were one flat run
//! of some two hundred types with no structure at all, in a file that is also
//! the crate root and the place every shared identifier is defined — so the
//! vocabulary a reader needs first was buried under four thousand lines of the
//! vocabulary they need only when they are already looking at one message.
//!
//! Everything here is re-exported from the crate root, so nothing that names
//! one of these types had to change: this is where they are written, not a new
//! place they are reached from.
//!
//! Kept in one module rather than split by subject in the same move. The order
//! is the order it was in, which is what makes the change reviewable as a move;
//! subdividing it is a second change and wants to be one.

use musli::{Decode, Encode};

use crate::*;

/// Empty response after a volume change has been processed.
#[derive(Debug, Encode, Decode)]
pub struct Empty;

/// Set the state of a control target.
#[derive(Debug, Encode, Decode)]
pub struct UpdateStateRequest {
    /// The target to update the state for.
    pub target: ControlTarget,
    /// The gain to set.
    pub gain: f32,
    /// The mute state to set.
    pub mute: bool,
    /// The solo state to set.
    pub solo: bool,
}

impl UpdateStateRequest {
    /// Create an empty update link request.
    #[inline]
    pub fn empty(target: ControlTarget) -> Self {
        Self {
            target,
            gain: 1.0,
            mute: false,
            solo: false,
        }
    }
}

/// Empty response after a volume change has been processed.
#[derive(Debug, Encode, Decode)]
pub struct SetSoloResponse;

/// Port state update event.
#[derive(Debug, Encode, Decode)]
pub struct PortUpdatedEvent {
    /// The direction of the port who's volume was modified.
    pub direction: Direction,
    /// The port to set the volume for.
    pub port_id: PortId,
    /// The order of the port.
    pub order: u32,
    /// The channel layout of the port.
    pub kind: Kind,
    /// What the port carries. Fixed when the port was made, and reported here
    /// because everything drawing a strip has to know which of the two it is
    /// looking at before it draws a single control.
    #[musli(default)]
    pub signal: Signal,
    /// The gain to set.
    pub gain: f32,
    /// The input trim, as a linear gain. Only an input port applies it; an
    /// output port always reports unity.
    pub trim: f32,
    /// Which of the port's channels are inverted. Beside the trim because it
    /// sits where the trim does, at the head of the strip; an output port has
    /// nothing ahead of it and always reports [`Polarity::FLAT`].
    pub polarity: Polarity,
    /// The balance across the port's channels. Only a stereo port has sides to
    /// balance; a mono port always reports centre.
    pub balance: f32,
    /// Whether the port is muted.
    pub mute: bool,
    /// Whether the port is soloed.
    pub solo: bool,
    /// Whether the port is exempt from an in-place solo, and present in the cue
    /// whenever anything is soloed. See [`SetSoloSafeRequest`].
    pub solo_safe: bool,
    /// Whether frequency-domain (spectrum) analysis is enabled for the port.
    pub analyze: bool,
    /// Where the port's meter (and analyzer) taps its signal.
    pub meter: Insertion,
    /// Whether this port is a monitor: somewhere the solo cue is heard. Only an
    /// output port can be one, so an input port always reports `false`.
    pub monitor: bool,
    /// Whether any lane tapping this strip is armed.
    ///
    /// **Derived, and reported rather than stored.** The button is a proxy for
    /// the lanes; what decides whether a take is captured is the lane's own arm
    /// and nothing else. See [`SetStripRecordRequest`].
    pub record: bool,
}

/// One source feeding a bus has changed.
#[derive(Debug, Encode, Decode)]
pub struct BusInputUpdatedEvent {
    /// The bus the source feeds.
    pub bus_id: BusId,
    /// The input port the signal is taken from.
    pub from_port: PortId,
    /// Whether the link is enabled in the browser.
    pub enabled: bool,
    /// The gain to set.
    pub gain: f32,
    /// How the source sits between the bus channels it is delivered into, from
    /// -1 (fully left) through 0 (centred) to +1 (fully right).
    pub balance: f32,
    /// Whether the port is muted.
    pub mute: bool,
    /// Whether the port is soloed.
    pub solo: bool,
    /// Whether the send is exempt from an in-place solo, and present in the cue
    /// whenever anything is soloed. See [`SetSoloSafeRequest`].
    pub solo_safe: bool,
    /// Whether frequency-domain (spectrum) analysis is enabled for this link.
    pub analyze: bool,
    /// Where the link's meter (and analyzer) taps its signal.
    pub meter: Insertion,
    /// Where this route injects the source signal, relative to the source
    /// fader.
    pub insertion: Insertion,
    /// Which source channels feed which channels of the bus.
    pub channels: ChannelMap,
}

/// One destination the bus mix is delivered to has changed.
///
/// The output side carries no fader: what leaves the bus has already passed the
/// bus fader and its chains, so a destination is nothing but a channel
/// assignment. Whether it delivers anything is that assignment resolved against
/// the two layouts in play, so it is not carried separately and cannot go stale
/// when one of them changes.
#[derive(Debug, Encode, Decode)]
pub struct BusOutputUpdatedEvent {
    /// The bus the mix comes from.
    pub bus_id: BusId,
    /// The output port the mix is delivered to.
    pub to_port: PortId,
    /// Which bus channels feed which channels of the destination.
    pub channels: ChannelMap,
}

/// One **direct out** — an input delivered straight to an output, with no bus in
/// between — has changed.
///
/// Shaped almost exactly like [`BusOutputUpdatedEvent`], and that is the whole
/// idea: a direct out carries no fader, so what is said about one is where it
/// reads and which channels it takes.
///
/// The one field the bus's own destination has not got is the **tap**, and the
/// difference is the model rather than an oversight: a bus's destination takes
/// the finished mix, while a direct out is taken off a *strip* and every strip
/// here has four points. See [`DIRECT_OUT_INSERTION`], which is what one reads
/// until somebody moves it.
#[derive(Debug, Encode, Decode)]
pub struct PortOutputUpdatedEvent {
    /// The input port the signal is taken from.
    pub from_port: PortId,
    /// The output port it is delivered to.
    pub to_port: PortId,
    /// Which source channels feed which channels of the destination.
    pub channels: ChannelMap,
    /// Where on the source strip the signal is taken.
    pub insertion: Insertion,
}

/// Remove a port.
#[derive(Debug, Encode, Decode)]
pub struct PortRemovedEvent {
    /// The identifier of the port.
    pub port_id: PortId,
}

/// Update a bus.
#[derive(Debug, Encode, Decode)]
pub struct BusUpdatedEvent {
    /// The bus being updated.
    pub bus_id: BusId,
    /// The order of the bus.
    pub order: u32,
    /// The channel layout of the bus: how wide its mix is, and the default
    /// routing the links on either side of it take.
    pub kind: Kind,
    /// What the bus carries. Fixed when it was made, and reported here for the
    /// reason a port's is: everything drawing a strip has to know which of the
    /// two before it draws a control.
    #[musli(default)]
    pub signal: Signal,
    /// The gain of the bus.
    pub gain: f32,
    /// How the finished mix sits between the bus's channels, from -1 (fully
    /// left) through 0 (centred) to +1 (fully right). Only a stereo bus has
    /// sides to balance; a mono bus always reports centre.
    pub balance: f32,
    /// Whether the bus is muted.
    pub mute: bool,
    /// Whether the bus is soloed.
    pub solo: bool,
    /// Whether the bus is exempt from an in-place solo, and present in the cue
    /// whenever anything is soloed. A reverb return is a bus, and is the case
    /// this exists for. See [`SetSoloSafeRequest`].
    pub solo_safe: bool,
    /// Where the bus's meter (and analyzer) taps its signal.
    pub meter: Insertion,
    /// Whether frequency-domain (spectrum) analysis is enabled for the bus.
    /// Each source feeding the bus carries its own.
    pub analyze: bool,
    /// Whether any lane tapping this strip is armed; see
    /// [`PortUpdatedEvent::record`].
    pub record: bool,
}

/// Remove a bus.
#[derive(Debug, Encode, Decode)]
pub struct BusRemovedEvent {
    /// The bus being updated.
    pub bus_id: BusId,
}

/// Update the order of a collection of ports.
#[derive(Debug, Encode, Decode)]
pub struct PortsOrderedEvent {
    /// Port orders to update.
    pub orders: Vec<(PortId, u32)>,
}

/// Update the order of a collection of buses.
#[derive(Debug, Encode, Decode)]
pub struct BusesOrderedEvent {
    /// Bus orders to update.
    pub orders: Vec<(BusId, u32)>,
}

/// One published window of cycle timings, as accumulated rather than as
/// averaged.
///
/// The raw accumulators are what travel and what is stored, never a finished
/// average and deviation, because these five numbers **merge**: two adjacent
/// windows combine by taking the smaller `min`, the larger `max` and the sums of
/// the rest, and the average and the deviation of the pair then come out exact.
///
/// That is the whole reason the chart can zoom. Merging bars is not averaging
/// averages, which is a different number, and wrong in precisely the case the
/// chart is read for: one slow cycle in an otherwise quiet minute survives a
/// merge as the merged window's `max`, where an average of averages would bury
/// it.
/// **Not `Copy` since the devices joined it**, which is deliberate rather than
/// merely a consequence: a window is a small allocation now, and every path that
/// used to copy one has to say that it is cloning a list. The audio thread
/// already builds a `Vec<DeviceHealth>` on the same one-second tick that pushes
/// this, so nothing on that path acquired a new *kind* of work — see
/// `SharedState::update_timings`.
#[derive(Debug, Default, Clone, PartialEq, Eq, Encode, Decode)]
pub struct TimingSample {
    /// The sum of every cycle measured in the window.
    pub sum: u64,
    /// The sum of each of those cycles squared; see [`TimingSample::deviation`].
    pub sum_squares: u64,
    /// How many cycles were measured.
    pub count: u64,
    /// The fastest cycle in the window.
    pub min: u64,
    /// The slowest cycle in the window, which is what a window is judged by: the
    /// graph waits for nobody, so one late cycle is a glitch however quiet the
    /// rest of the second was.
    pub max: u64,
    /// What went wrong *during this window*, and not since the counters were
    /// last cleared.
    ///
    /// A delta rather than a running total, because that is the only form that
    /// merges: two adjacent windows combine by adding, exactly as the sums
    /// above do, so the column a merge produces is the glitches that happened
    /// under it. Totals would have to be subtracted rather than added, and the
    /// subtraction would be wrong across a clear.
    ///
    /// It is worked out on the server, where the counters are monotonic and the
    /// window before this one is still to hand. A client diffing what it is sent
    /// could only ever difference two readings that had already been differenced
    /// for it.
    pub health: HealthEvent,
    /// The same window seen per device, for a backend that opens its own.
    ///
    /// **In the window rather than in a ring of its own**, so that one sequence
    /// numbers both and a column of the chart cannot be showing the desk at one
    /// moment and a device at another. It also means the zoom is free: merging a
    /// column merges its devices by the same rule, and a device is matched by
    /// name so an endpoint that came or went inside a merged stretch still has
    /// exactly its own troubles under it.
    ///
    /// Empty for a graph backend, which has one clock for the whole of itself
    /// and nothing per device to say — so on PipeWire this costs a window
    /// nothing at all.
    #[musli(default, skip_encoding_if = Vec::is_empty)]
    pub devices: Vec<DeviceWindow>,
}

impl TimingSample {
    /// Whether anything was measured. A window of zeroes is not a machine with
    /// nothing to do, it is a machine that has not reported.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// Fold another window into this one, giving the window that spans both.
    ///
    /// Exact, not approximate, which is the property the whole chart rests on.
    pub fn merge(&mut self, other: &TimingSample) {
        // Ahead of the tests below, and outside both of the early returns: a
        // glitch counted in a window whose cycles were never timed is still a
        // glitch, and dropping it because the timings beside it were empty is
        // the one way a merged column could report fewer faults than the
        // windows under it. The devices are folded here for the same reason —
        // an endpoint's trouble outlives a second in which nothing was timed.
        self.health.merge(&other.health);
        self.merge_devices(&other.devices);

        if other.is_empty() {
            return;
        }

        // An empty window has a `min` of zero, which would win every comparison
        // and report a fastest cycle that was never measured.
        if self.is_empty() {
            let health = self.health;
            let devices = mem::take(&mut self.devices);

            self.clone_from(other);

            self.health = health;
            self.devices = devices;
            return;
        }

        self.sum = self.sum.saturating_add(other.sum);
        self.sum_squares = self.sum_squares.saturating_add(other.sum_squares);
        self.count = self.count.saturating_add(other.count);
        self.min = self.min.min(other.min);
        self.max = self.max.max(other.max);
    }

    /// Fold another window's devices into these, **matched by name**.
    ///
    /// A device livemix opened part-way through a merged stretch appears in only
    /// some of the windows under it, and one it closed in the rest — so a merge
    /// that walked the two lists in step would put one endpoint's troubles under
    /// another's name the moment the lists differed by a single entry.
    ///
    /// Linear against a list that is as long as the machine has endpoints, which
    /// is a handful; a map keyed by a `String` per column would allocate far more
    /// than the scan costs.
    fn merge_devices(&mut self, others: &[DeviceWindow]) {
        for other in others {
            match self
                .devices
                .iter_mut()
                .find(|device| device.device == other.device)
            {
                Some(device) => device.merge(other),
                None => self.devices.push(other.clone()),
            }
        }
    }

    /// The mean cycle across the window.
    #[inline]
    pub fn average(&self) -> u64 {
        if self.count == 0 {
            return 0;
        }

        self.sum / self.count
    }

    /// How far a typical cycle in the window sat from its average.
    ///
    /// The reading that says whether an average is worth trusting: a graph whose
    /// cycles all take much the same time and one that alternates between idle
    /// and nearly-late have the same average and are not the same machine to mix
    /// on, and it is the second that is about to glitch.
    ///
    /// Worked out in floating point rather than in integers, because
    /// `E[x^2] - E[x]^2` subtracts two nearly equal numbers whenever the spread
    /// is small (the common case), and in `u64` that borrows below zero and
    /// wraps. Clamped at zero for the same reason: with the terms this close,
    /// rounding alone can put a variance that is really zero a hair under it.
    #[inline]
    pub fn deviation(&self) -> u64 {
        if self.count == 0 {
            return 0;
        }

        let count = self.count as f64;
        let mean = self.sum as f64 / count;
        let variance = (self.sum_squares as f64 / count) - (mean * mean);
        variance.max(0.0).sqrt() as u64
    }
}

/// Every window the server is still keeping, oldest first.
///
/// Sent whole when a client connects and never again: [`TimingsWindowsEvent`]
/// carries the windows published after it, which each client appends to the copy
/// it was handed. Restating an hour of history once a second would be the same
/// hundred kilobytes over and over to say that one second had passed.
///
/// This is also exactly what is written to the `cache` table on the way out, so
/// the history survives a restart rather than starting from nothing every time
/// livemix is launched.
#[derive(Debug, Default, Encode, Decode)]
pub struct TimingsHistoryEvent {
    /// Which window `samples[0]` is, counted from the first the server ever
    /// published.
    ///
    /// A position in the history has to be nameable in a way that survives the
    /// ring rolling forward, or a chart zoomed into a stretch of the past would
    /// slide off it one window a second. An index from the front cannot do
    /// that; this can.
    ///
    /// Cached along with the windows and put back with them, so the numbering
    /// carries across a restart. A browser records which stretch of the chart it
    /// is looking at in these terms, and a run that started counting from zero
    /// again would leave it frozen on some unrelated minute.
    pub first: u64,
    /// Oldest first, so appending is a push and the newest is the last.
    pub samples: Vec<TimingSample>,
}

impl TimingsHistoryEvent {
    /// Encode for the `cache` table.
    ///
    /// `musli::storage` rather than the JSON every `config` row is written in:
    /// this is an hour of numbers that nobody edits by hand and only this build
    /// reads back, so the compact positional format is the right one, and the
    /// column it lands in is `ANY` precisely so a blob can be stored beside the
    /// text and integers the other keys use.
    ///
    /// The format is positional, so a field added to [`TimingSample`] will not
    /// read against bytes written by an older build. That is why
    /// [`Self::from_storage`] is allowed to fail and why the caller treats a
    /// failure as "no history yet" rather than as an error: a cache that cannot
    /// be read is a cache to throw away, not a startup to abort.
    pub fn to_storage(&self) -> Result<Vec<u8>, musli::storage::Error> {
        musli::storage::to_vec(self)
    }

    /// Decode what [`Self::to_storage`] wrote.
    pub fn from_storage(bytes: &[u8]) -> Result<Self, musli::storage::Error> {
        musli::storage::from_slice(bytes)
    }
}

/// The windows published since the last of these, to be appended to the history
/// the client was handed on connect.
///
/// The windows themselves rather than the live reading in [`TimingsEvent`],
/// because the two are not on the same clock: the audio thread publishes a
/// window when it has accumulated a second of cycles, and the socket ticks on a
/// second of its own. They drift, so a client appending whatever the live
/// reading happened to be at each tick stored some windows twice and missed
/// others: invisible while a window was only cycle times, and a lie the moment
/// one carries the glitches that happened under it.
///
/// So the server sends what it has actually stored, and says where it goes.
/// Usually one window, sometimes none, in which case nothing is sent at all.
#[derive(Debug, Default, Encode, Decode)]
pub struct TimingsWindowsEvent {
    /// Which window `samples[0]` is; see [`TimingsHistoryEvent::first`]. Always
    /// the one after the last window this client was sent, so a gap is a client
    /// that fell further behind than the server keeps.
    pub first: u64,
    /// Oldest first.
    pub samples: Vec<TimingSample>,
}

/// What one device livemix has open has had to put up with, and put the desk
/// through, since it was opened.
///
/// **A desk-wide count says a machine is glitching; this says which device and
/// which way round.** A backend that opens its own devices has as many clocks as
/// it has endpoints, each with a buffer of its own that can be set separately —
/// so "something xrun" is not a diagnosis, and the reading somebody actually
/// needs is which endpoint could not keep up and whether it was livemix that was
/// late to it or it that was late to livemix. [`HealthEvent`] is still what the
/// tray and the badge read; these are what the DSP panel breaks that down into.
///
/// **Totals since the stream was opened, not a rolling window.** Changing a
/// device's buffer size reopens it, which starts these at zero — and that is
/// exactly the question they are read for: a size is set, and what it does is
/// whatever climbs from there. A rolling minute would answer a different
/// question and would take the evidence away while somebody was reading it.
///
/// Empty for a graph backend, which has one clock for the whole of itself and
/// nothing per device to say.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct DeviceHealth {
    /// The name the device is published under, which is what ties this reading
    /// to the row that names it on the settings page and in the patchbay.
    pub device: String,
    /// What it is: played into, or read from. See [`Role`].
    pub role: Role,
    /// What livemix opened it at, in frames. The same number
    /// [`graph::period::RUNNING`] carries, repeated here so a reading and the
    /// size it is about arrive together.
    pub period: u32,
    /// How many frames the buffer audio actually moves through holds. See
    /// [`graph::period::BUFFER`].
    pub buffer: u32,
    /// Frames a render device was going to be missing by its next wake.
    ///
    /// **livemix did not produce enough.** The remedy is upstream of the device:
    /// a larger block size, or less work per cycle.
    pub short: u64,
    /// Wakes at which a render device had already run dry.
    ///
    /// **livemix did not arrive in time**, whatever it was carrying. The device
    /// played the end of its buffer and then played whatever was left in it
    /// before this thread was next scheduled, so the remedy is a larger buffer
    /// on *this device* — no amount of mixing headroom reaches it.
    pub late: u64,
    /// Packets a capture device reported as discontinuous.
    ///
    /// **The device dropped frames because livemix read them too late.** The
    /// engine keeps one buffer and overwrites it whether or not anybody read it;
    /// this is the only record that anything was lost, since what arrives is
    /// simply shorter.
    pub discontinuities: u64,
    /// Cycles a capture device could not supply a whole block for, and
    /// contributed silence to.
    ///
    /// **The one that names who held the desk up.** Every other counter here is
    /// a device being served badly; this is a device serving the desk badly.
    pub missed: u64,
    /// Frames its buffering threw away because it filled.
    pub dropped: u64,
    /// Frames its buffering invented because it ran dry.
    pub starved: u64,
    /// The least it has had in hand at a service since it was opened, in frames.
    ///
    /// **The only reading here that answers before anything has gone wrong.**
    /// Every counter above is a fault that has already been heard; this is how
    /// close the device came to one, which is what "is this buffer size viable
    /// on this machine" is really asking. A device that has run for ten minutes
    /// and never dropped below three hundred frames has room to spare; one that
    /// touched four is a scheduling hiccup away from the counters above moving,
    /// and having not glitched *yet* says nothing about the next minute.
    ///
    /// What "in hand" is differs by side, because what runs out differs by side.
    /// On a playback device it is what the endpoint still had to play when
    /// livemix arrived — everything it puts out between two wakes comes out of
    /// that. On a capture device it is what was waiting over and above the block
    /// the cycle took, since at zero the next cycle is the one it misses.
    ///
    /// `None` until it has been served once.
    pub slack: Option<u32>,
}

/// One device's troubles **over one published window**, which is what puts it
/// on the same chart as everything else.
///
/// [`DeviceHealth`] is a total since the endpoint was opened, and a total is the
/// one form that cannot be drawn against time: every column of a chart made from
/// one would be at least as tall as the column before it, so a device that
/// glitched once an hour ago would read as glitching still. This is the same
/// counters differenced window by window ([`DeviceWindow::since`]), which is the
/// only form that **merges** — and merging exactly is what lets the chart zoom
/// without losing the moment somebody zoomed in to find. Same argument, same
/// shape, as [`TimingSample::health`].
///
/// The sizes ride along because a count of frames means nothing without them: a
/// device that dropped forty frames out of a buffer of nine hundred and sixty
/// and one that dropped forty out of a hundred and twenty are not the same
/// report.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct DeviceWindow {
    /// The name it is published under; see [`DeviceHealth::device`]. What ties a
    /// column here to the device it is about, across a merge and across windows
    /// in which the endpoint was not open at all.
    pub device: String,
    /// What it is: played into, or read from. See [`Role`].
    pub role: Role,
    /// What it was open at over this window, in frames, and how much the buffer
    /// audio moves through holds. Carried rather than differenced: a size is a
    /// state and not a count, so a merge takes the **later** of two rather than
    /// adding them.
    pub period: u32,
    pub buffer: u32,
    /// The least it had in hand at any service in this window, in frames.
    ///
    /// A minimum rather than a sum, so a merge takes the smaller of two — the
    /// worst moment in a stretch is the worst moment in one of its halves.
    /// `None` is a window in which it was never served, which is not the same as
    /// one in which it had no room.
    pub slack: Option<u32>,
    /// The six counters, each a delta over this window. See [`DeviceHealth`] for
    /// what every one of them means; they are the same counters and this is the
    /// same reading, differenced.
    pub short: u64,
    pub late: u64,
    pub discontinuities: u64,
    pub missed: u64,
    pub dropped: u64,
    pub starved: u64,
}

impl DeviceWindow {
    /// Every counter added up, which is what a bar's height is drawn from.
    ///
    /// All six are faults here, unlike [`HealthEvent::total`], which has one
    /// counter to leave out: a device has nothing that reads non-zero in the
    /// ordinary course of starting up.
    #[inline]
    pub fn total(&self) -> u64 {
        let DeviceWindow {
            device: _,
            role: _,
            period: _,
            buffer: _,
            slack: _,
            short,
            late,
            discontinuities,
            missed,
            dropped,
            starved,
        } = *self;

        short
            .saturating_add(late)
            .saturating_add(discontinuities)
            .saturating_add(missed)
            .saturating_add(dropped)
            .saturating_add(starved)
    }

    /// This device's totals relative to where they stood at the end of the last
    /// window, which is what one window's worth of trouble *is*.
    ///
    /// The sizes and the slack are carried rather than differenced; see the
    /// fields.
    pub fn since(health: &DeviceHealth, baseline: Option<&DeviceHealth>) -> DeviceWindow {
        // A device opened during this window has no baseline, and its totals are
        // then already the window's own: it counted nothing before it existed.
        let zero = DeviceHealth {
            device: health.device.clone(),
            role: health.role,
            period: health.period,
            buffer: health.buffer,
            short: 0,
            late: 0,
            discontinuities: 0,
            missed: 0,
            dropped: 0,
            starved: 0,
            slack: None,
        };

        let baseline = baseline.unwrap_or(&zero);

        DeviceWindow {
            device: health.device.clone(),
            role: health.role,
            period: health.period,
            buffer: health.buffer,
            slack: health.slack,
            short: health.short.saturating_sub(baseline.short),
            late: health.late.saturating_sub(baseline.late),
            discontinuities: health
                .discontinuities
                .saturating_sub(baseline.discontinuities),
            missed: health.missed.saturating_sub(baseline.missed),
            dropped: health.dropped.saturating_sub(baseline.dropped),
            starved: health.starved.saturating_sub(baseline.starved),
        }
    }

    /// Fold another window of the **same device** into this one.
    ///
    /// Counts add, sizes take the later, and the slack takes the smaller. The
    /// caller matches by [`DeviceWindow::device`]; merging two devices would be
    /// a column that says one endpoint did what two of them did.
    #[inline]
    pub fn merge(&mut self, other: &DeviceWindow) {
        self.short = self.short.saturating_add(other.short);
        self.late = self.late.saturating_add(other.late);
        self.discontinuities = self.discontinuities.saturating_add(other.discontinuities);
        self.missed = self.missed.saturating_add(other.missed);
        self.dropped = self.dropped.saturating_add(other.dropped);
        self.starved = self.starved.saturating_add(other.starved);

        // Later wins, and `other` is always the later of the two: a merge walks
        // the history forwards. A size that changed under a merged column is a
        // device that was reopened inside it, and what it is running at *now* is
        // the honest answer to a reading labelled with its size.
        self.period = other.period;
        self.buffer = other.buffer;
        self.role = other.role;

        // The worst moment in a stretch is the worst moment in one of its
        // halves; a window in which it was never served has no worst moment and
        // must not win over one that has.
        self.slack = match (self.slack, other.slack) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
    }
}

/// What every device livemix has open is doing, published together because they
/// are read together: the question is which of them is the problem.
#[derive(Debug, Default, Clone, PartialEq, Eq, Encode, Decode)]
pub struct DevicesHealthEvent {
    /// One per open endpoint, in the order the backend holds them. Empty for a
    /// backend with no devices of its own.
    pub devices: Vec<DeviceHealth>,
}

/// An event emitted to provide diagnostics to the connected client about the
/// state of the DSP by how long it takes to process audio samples.
#[derive(Debug, Encode, Decode)]
pub struct TimingsEvent {
    /// The sum of samples.
    pub sum: u64,
    /// The sum of each sample squared.
    ///
    /// Published rather than a finished deviation, exactly as `sum` is published
    /// rather than an average: with `count` beside them these three are the whole
    /// of what any spread can be worked out from, and a reader wanting the
    /// variance has `sum_squares / count - (sum / count)^2` without the server
    /// having to guess which of the two forms it wanted.
    pub sum_squares: u64,
    /// The number of samples.
    pub count: u64,
    /// The minimum timing.
    pub min: u64,
    /// The maximum timing.
    pub max: u64,
    /// What has gone wrong over the last [`HEALTH_WINDOW`] published windows.
    ///
    /// A rolling minute rather than a total since livemix started, so that it
    /// falls back to zero once a machine stops glitching and there is nothing to
    /// dismiss. Every reader gets this same reading (the tray, the status bar,
    /// and the DSP window), which is the whole point of the server working it
    /// out. See [`HealthEvent`].
    pub health: HealthEvent,
}

/// How many published windows [`TimingsEvent::health`] covers.
///
/// The server publishes one a second, so this is the last minute.
///
/// Stated here rather than on either side of the socket, because it is what that
/// field *means*: anything labelling the number has to name the same stretch the
/// server summed it over, and a tray saying "glitches" while a browser says "in
/// the last minute" would be two readings of one counter that disagree about
/// what they are counting.
pub const HEALTH_WINDOW: usize = 60;

/// DSP health counters. Any non-zero value [`HealthEvent::total`] counts is an
/// audible glitch.
///
/// Every buffer in a process cycle is exactly one cycle (`node.duration`) long,
/// and the cycle cannot wait for anything: audio that is not there when the
/// cycle runs is silence, and a buffer that is not the expected length has been
/// truncated or padded. The counters name exactly those two failures, on each
/// side of the mix.
///
/// Three further counters cover failures that leave no gap behind and so are
/// invisible to the four above: a peer that never reads what it was handed
/// ([`Self::output_stalled`]), and a port on either side that silently takes no
/// part in the cycle at all ([`Self::input_inactive`],
/// [`Self::output_inactive`]). All three can run for minutes while every other
/// counter reads zero.
///
/// **Not-yet is not a fault, and the inactive pair is where it goes.** A port or
/// a mix still negotiating, or one that has never produced a block, is silent
/// without having dropped anything, and counting it as an xrun would mean every
/// link ever made reads as a glitch for as long as the window holds it. Only one
/// of the pair is left out of [`Self::total`], though — see there.
///
/// The same numbers say two different things depending on where they are read,
/// and the difference matters:
///
/// - As **running totals**, inside the backend, where the audio thread only ever
///   adds to them.
/// - As a **delta**, everywhere else. [`TimingSample::health`] is what went
///   wrong under one window, and [`TimingsEvent::health`] is the last
///   [`HEALTH_WINDOW`] of those added up. Only this form adds up at all, which is
///   what lets the chart merge columns.
///
/// Nothing outside the backend ever sees the running total, and nothing needs to
/// clear anything. A total only goes up, so it had to have a baseline moved
/// under it by hand to stay useful, and until somebody did that the tray went on
/// warning about a fault from an hour ago: a warning that has to be ignored to
/// be used. A rolling minute answers the question either of them is actually
/// read for, which is whether it is glitching *now*.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Encode, Decode)]
pub struct HealthEvent {
    /// A connected input mix had no data ready when the cycle ran, so it
    /// contributed silence.
    ///
    /// Only counted once that source has delivered at least one block. Before
    /// that it is [`Self::input_inactive`] instead — see there for why.
    pub input_xruns: u64,
    /// An input mix took no part in the cycle and had none to take: its buffers
    /// were not negotiated yet, it had never delivered a block, or the block it
    /// handed over was empty.
    ///
    /// The way in of what [`Self::output_inactive`] is on the way out, and told
    /// apart from [`Self::input_xruns`] for the same reason. A mix is listed
    /// from the moment its IO area is mapped, which is before its buffers exist
    /// and before the peer has run a cycle, and an async IO area decouples the
    /// two ends by a further cycle — so every source that starts playing is
    /// silent for a few cycles by construction. Counted as xruns, that painted a
    /// fault across a rolling minute of the whole desk's health every time
    /// anything began to play.
    ///
    /// Sustained counts are the reading worth having: a source that never
    /// finishes negotiating, or one still linked that has stopped producing.
    pub input_inactive: u64,
    /// An output port had no free buffer when the cycle ran, so it produced
    /// nothing at all.
    pub output_xruns: u64,
    /// An input mix delivered a block that was not exactly one cycle long.
    pub input_size_mismatch: u64,
    /// An acquired output buffer was too small to hold a whole cycle.
    pub output_size_mismatch: u64,
    /// A downstream peer had not consumed the block it was handed last time
    /// before the next one overwrote it, so a whole cycle was dropped unread.
    pub output_stalled: u64,
    /// An output port took no part in the cycle because its format was not
    /// negotiated or it had no buffers yet, so its peers saw a stale block.
    pub output_inactive: u64,
    /// A MIDI message reached an output port and did not leave it.
    ///
    /// **Not the same thing as a message that had to wait.** A cycle carrying
    /// more than the negotiated buffer holds publishes what fits and the rest
    /// lead the next cycle, which costs a cycle of latency and loses nothing;
    /// that is the ordinary answer and is counted nowhere. This is the case with
    /// no such answer: a single message larger than an entire buffer, which
    /// cannot be split because a sequence item is a whole message, and a channel
    /// already holding as many as it is provisioned for.
    ///
    /// An xrun in the sense that matters — signal handed to livemix that did not
    /// come out the other side — and worth its own row rather than folding into
    /// [`Self::output_stalled`], because the two say opposite things about
    /// whose fault it is: a stall is a peer that cannot keep pace, and this is
    /// livemix declining to carry something.
    #[musli(default)]
    pub output_events_dropped: u64,
    /// A block of a recording was dropped because the buffer between the audio
    /// thread and the disk was full: the writer has not run in the couple of
    /// seconds that buffer holds, so there is a hole in the take.
    ///
    /// An xrun like any other here, and reported as one deliberately. It is the
    /// *only* thing a slow disk is allowed to do — the process callback never
    /// waits on one, so a recording that cannot keep up loses audio rather than
    /// costing a cycle.
    pub track_overruns: u64,
    /// A block of playback was not there when the cycle wanted it, so the track
    /// contributed silence.
    ///
    /// The same fault seen from the other end. Expected for a cycle or two after
    /// a seek, which is what a seek sounds like; sustained counts mean the disk
    /// is not keeping up with what is being played back.
    pub track_underruns: u64,
    /// The graph asked for a cycle livemix cannot run — a quantum past the
    /// limit its buffers are advertised against, or a cycle whose clock has not
    /// been reported yet — so the cycle was skipped whole.
    ///
    /// **Skipped rather than fatal, which is why it is counted.** Growing every
    /// accumulator from the realtime callback is not on offer, and neither is
    /// ending audio for the life of the process over a daemon configured with a
    /// larger `clock.quantum-limit` than livemix was built for: the condition
    /// clears itself the moment the graph comes back inside the limit, and a
    /// counter is what says it happened at all.
    pub cycles_skipped: u64,
    /// Frames thrown away because a capture device's clock ran ahead of the one
    /// livemix is pacing against, and the buffer between them filled.
    ///
    /// **The one fault that belongs to having more than one clock**, which is a
    /// state a graph server hides and a backend opening devices directly cannot.
    /// Two cards nominally at 48k are not at the same 48k, so livemix reads each
    /// capture endpoint at a ratio that holds its buffer near a target fill; that
    /// loop absorbs real drift, which is parts per million. Reaching the bound
    /// means something else — a device that stopped, a wake that never came.
    pub drift_dropped: u64,
    /// Frames invented, because it ran behind and the buffer ran dry.
    ///
    /// The same fault from the other side, and read together with
    /// [`Self::drift_dropped`]: one of them climbing says which way the clocks
    /// are apart, and both climbing says the wakes are not arriving at all.
    pub drift_starved: u64,
}

impl HealthEvent {
    /// Whether nothing went wrong. Zero across the board is the reading this is
    /// consulted for, so it is worth a name.
    #[inline]
    pub fn is_clean(&self) -> bool {
        self.total() == 0
    }

    /// Every counter that names a *fault*, added up — which is what anything
    /// reporting whether something went wrong wants rather than what.
    ///
    /// **[`Self::input_inactive`] is deliberately not in it.** It reads non-zero
    /// for a few cycles every time anything starts playing, because a link is
    /// silent by construction until both of its ends have run a cycle, and
    /// silence mixed for a source with nothing to give is the correct output
    /// rather than a gap in anything. Counted here it would colour the tray and
    /// the status badge for a rolling minute after every stream that begins — a
    /// warning that has to be ignored to be used, which is what this reading was
    /// made a rolling minute to stop being. It is still reported in the DSP
    /// panel, where a sustained count is the reading worth having.
    ///
    /// [`Self::output_inactive`] *is* counted, and the asymmetry is real: a
    /// silent output port leaves its peers re-reading the block they already
    /// have, which is audible. A silent input leaves silence, which is what the
    /// source was giving.
    #[inline]
    pub fn total(&self) -> u64 {
        let HealthEvent {
            input_xruns,
            input_inactive: _,
            output_xruns,
            input_size_mismatch,
            output_size_mismatch,
            output_stalled,
            output_inactive,
            output_events_dropped,
            track_overruns,
            track_underruns,
            cycles_skipped,
            drift_dropped,
            drift_starved,
        } = *self;

        input_xruns
            .saturating_add(output_xruns)
            .saturating_add(input_size_mismatch)
            .saturating_add(output_size_mismatch)
            .saturating_add(output_stalled)
            .saturating_add(output_inactive)
            .saturating_add(output_events_dropped)
            .saturating_add(track_overruns)
            .saturating_add(track_underruns)
            .saturating_add(cycles_skipped)
            .saturating_add(drift_dropped)
            .saturating_add(drift_starved)
    }

    /// These counters relative to an earlier `baseline`, per counter, saturating
    /// at zero.
    ///
    /// This is what "cleared" means where they are kept as running totals, and
    /// it is also how a window's own glitch count is arrived at: the totals at
    /// the end of it against the totals at the end of the one before. The totals
    /// themselves only ever go up.
    #[inline]
    pub fn since(&self, baseline: &HealthEvent) -> HealthEvent {
        HealthEvent {
            input_xruns: self.input_xruns.saturating_sub(baseline.input_xruns),
            input_inactive: self.input_inactive.saturating_sub(baseline.input_inactive),
            output_xruns: self.output_xruns.saturating_sub(baseline.output_xruns),
            input_size_mismatch: self
                .input_size_mismatch
                .saturating_sub(baseline.input_size_mismatch),
            output_size_mismatch: self
                .output_size_mismatch
                .saturating_sub(baseline.output_size_mismatch),
            output_stalled: self.output_stalled.saturating_sub(baseline.output_stalled),
            output_inactive: self
                .output_inactive
                .saturating_sub(baseline.output_inactive),
            output_events_dropped: self
                .output_events_dropped
                .saturating_sub(baseline.output_events_dropped),
            cycles_skipped: self.cycles_skipped.saturating_sub(baseline.cycles_skipped),
            track_overruns: self.track_overruns.saturating_sub(baseline.track_overruns),
            track_underruns: self
                .track_underruns
                .saturating_sub(baseline.track_underruns),
            drift_dropped: self.drift_dropped.saturating_sub(baseline.drift_dropped),
            drift_starved: self.drift_starved.saturating_sub(baseline.drift_starved),
        }
    }

    /// Add another window's counters to these.
    ///
    /// Only ever meaningful between two deltas: adding two running totals is
    /// not a total of anything. See [`TimingSample::health`].
    #[inline]
    pub fn merge(&mut self, other: &HealthEvent) {
        self.input_xruns = self.input_xruns.saturating_add(other.input_xruns);
        self.input_inactive = self.input_inactive.saturating_add(other.input_inactive);
        self.output_xruns = self.output_xruns.saturating_add(other.output_xruns);
        self.input_size_mismatch = self
            .input_size_mismatch
            .saturating_add(other.input_size_mismatch);
        self.output_size_mismatch = self
            .output_size_mismatch
            .saturating_add(other.output_size_mismatch);
        self.output_stalled = self.output_stalled.saturating_add(other.output_stalled);
        self.output_inactive = self.output_inactive.saturating_add(other.output_inactive);
        self.output_events_dropped = self
            .output_events_dropped
            .saturating_add(other.output_events_dropped);
        self.cycles_skipped = self.cycles_skipped.saturating_add(other.cycles_skipped);
        self.track_overruns = self.track_overruns.saturating_add(other.track_overruns);
        self.track_underruns = self.track_underruns.saturating_add(other.track_underruns);
        self.drift_dropped = self.drift_dropped.saturating_add(other.drift_dropped);
        self.drift_starved = self.drift_starved.saturating_add(other.drift_starved);
    }
}

/// Add a new port.
#[derive(Debug, Encode, Decode)]
pub struct AddPortRequest {
    /// The direction of the port to add.
    pub direction: Direction,
    /// The channel layout of the port.
    pub kind: Kind,
    /// What the port carries. **The only request that says so**; see
    /// [`Signal`] for why a port's signal is not something that can be changed
    /// afterwards.
    ///
    /// `default` so that a client built before ports carried anything but audio
    /// goes on being understood — its request says nothing here, which is
    /// exactly what [`Signal::Audio`] is spelled as.
    #[musli(default)]
    pub signal: Signal,
}

/// One of a port's configuration values, as the server now holds it.
#[derive(Debug, Encode, Decode)]
#[musli(global)]
pub struct PortConfigUpdatedEvent {
    pub port_id: PortId,
    pub key: ConfigKey,
    pub value: Value,
}

/// One of a bus's configuration values, as the server now holds it.
#[derive(Debug, Encode, Decode)]
#[musli(global)]
pub struct BusConfigUpdatedEvent {
    pub bus_id: BusId,
    pub key: ConfigKey,
    pub value: Value,
}

/// Remove a port.
#[derive(Debug, Encode, Decode)]
pub struct RemovePortRequest {
    /// The direction of the port to add.
    pub direction: Direction,
    /// The port to remove.
    pub port_id: PortId,
}

/// Rename a port.
#[derive(Debug, Encode, Decode)]
#[musli(global)]
pub struct SetPortConfigRequest {
    /// The port to configure.
    pub port_id: PortId,
    /// Which setting is being changed.
    pub key: ConfigKey,
    /// What to store against it.
    pub value: Value,
}

/// Set a port's channel layout, which is a column rather than a configuration
/// value: how wide a port is decides how much of the graph it occupies.
#[derive(Debug, Encode, Decode)]
pub struct SetPortKindRequest {
    pub port_id: PortId,
    pub kind: Kind,
}

/// Remove a port.
#[derive(Debug, Encode, Decode)]
pub struct ReorderPortRequest {
    /// The direction of the port to add.
    pub direction: Direction,
    /// The port to remove.
    pub port_id: PortId,
    /// Where to move the port.
    pub delta: i32,
}

/// Add a new port.
#[derive(Debug, Encode, Decode)]
pub struct AddBusRequest {
    /// The channel layout of the bus.
    pub kind: Kind,
    /// What the bus carries. Fixed for its life, exactly as a port's is; see
    /// [`Signal`]. A MIDI bus is a merge point — a bus with the summing taken
    /// out — and carries no fader, so nothing about it can be changed into an
    /// audio one afterwards.
    #[musli(default)]
    pub signal: Signal,
}

/// Remove a bus.
#[derive(Debug, Encode, Decode)]
pub struct RemoveBusRequest {
    /// The bus to remove.
    pub bus_id: BusId,
}

/// Rename a bus.
#[derive(Debug, Encode, Decode)]
#[musli(global)]
pub struct SetBusConfigRequest {
    /// The bus to configure.
    pub bus_id: BusId,
    /// Which setting is being changed.
    pub key: ConfigKey,
    /// What to store against it.
    pub value: Value,
}

/// Set a bus's channel layout, which is a column rather than a configuration
/// value: how wide the mix is decides what every route through it carries.
#[derive(Debug, Encode, Decode)]
pub struct SetBusKindRequest {
    pub bus_id: BusId,
    pub kind: Kind,
}

/// Remove a bus.
#[derive(Debug, Encode, Decode)]
pub struct ReorderBusRequest {
    /// The bus to remove.
    pub bus_id: BusId,
    /// Where to move the bus.
    pub delta: i32,
}

/// Add a DCA.
///
/// Carries nothing: a DCA has no channel layout to choose, because it carries no
/// signal. It is a fader and a name.
#[derive(Debug, Encode, Decode)]
pub struct AddDcaRequest;

/// Remove a DCA.
#[derive(Debug, Encode, Decode)]
pub struct RemoveDcaRequest {
    /// The DCA to remove.
    pub dca_id: DcaId,
}

/// Rename a DCA, or recolour it.
#[derive(Debug, Encode, Decode)]
#[musli(global)]
pub struct SetDcaConfigRequest {
    /// The DCA to configure.
    pub dca_id: DcaId,
    /// Which setting is being changed.
    pub key: ConfigKey,
    /// What to store against it.
    pub value: Value,
}

/// Move a DCA within the DCAs.
#[derive(Debug, Encode, Decode)]
pub struct ReorderDcaRequest {
    /// The DCA to move.
    pub dca_id: DcaId,
    /// Where to move the DCA.
    pub delta: i32,
}

/// Put a strip under a DCA, or take it back out.
///
/// One request for both directions rather than a pair, because assignment is a
/// membership rather than an action: what is being stated is where the strip
/// ends up, and a request that says so is idempotent.
#[derive(Debug, Encode, Decode)]
pub struct AssignDcaRequest {
    /// The DCA whose membership is changing.
    pub dca_id: DcaId,
    /// The strip being assigned or unassigned.
    pub target: DcaTarget,
    /// Whether the strip should be under this DCA afterwards.
    pub assigned: bool,
}

/// Designate an output port as a monitor, or stop it being one.
///
/// A monitor is where solo is heard: while anything is soloed, every monitor
/// carries the cue mix instead of whatever is normally routed into it. Only an
/// output port can be one, since a monitor is somewhere a signal leaves for.
#[derive(Debug, Encode, Decode)]
pub struct SetPortMonitorRequest {
    /// The port to update.
    pub port_id: PortId,
    /// Whether the port is a monitor.
    pub monitor: bool,
}

/// Exempt a strip from an in-place solo, or stop exempting it.
///
/// A solo-safe strip is not silenced when something else is soloed in place, and
/// is present in the cue whenever anything is soloed. Reverb returns and
/// talkback are what it is for: a channel auditioned without its return is not
/// what that channel sounds like, and a talkback that went away the moment
/// anything was soloed would go away exactly when it was needed.
///
/// One request for all four kinds of strip, keyed by [`ControlTarget`], because
/// that names exactly the things that carry a solo switch. It is deliberately
/// *not* folded into [`UpdateStateRequest`]: that one carries a fader and is
/// coalesced at knob rate, so putting a setting in it would give a stale drag
/// something more to put back.
#[derive(Debug, Encode, Decode)]
pub struct SetSoloSafeRequest {
    /// The strip to update.
    pub target: ControlTarget,
    /// Whether the strip is solo safe.
    pub solo_safe: bool,
}

/// Arm a strip for recording, or disarm it.
///
/// Half of what decides whether a take is captured; the other half is the arm on
/// each track ([`SetTrackArmRequest`]), and both have to be set. That is what
/// lets the button on the surface mean "this channel" while the tracks window
/// still decides which of the takes on it are wanted, without either surface
/// having to know about the other.
///
/// A [`TrackTarget`] rather than a [`ControlTarget`], because a DCA carries no
/// signal and so has nothing to arm. Its own request rather than a field of
/// [`UpdateStateRequest`], for the reason [`SetSoloSafeRequest`] is one: arming
/// is a setting, and a request that carries a fader is coalesced at knob rate.
///
/// **It is a proxy, not a flag of its own.** Arming a strip arms every lane
/// tapping it, and makes one — named after the strip — if there are none;
/// disarming it disarms them. What is reported back is whether any of them is
/// armed, which is where the button's light comes from. A strip carries no
/// record state anywhere: not in the database, not in a lock-free cell, and not
/// in what decides whether a take is captured.
#[derive(Debug, Encode, Decode)]
pub struct SetStripRecordRequest {
    /// The strip to arm or disarm.
    pub target: TrackTarget,
    /// Whether the lanes tapping it should be armed.
    pub record: bool,
}

/// Add a recording track bound to one strip.
///
/// The server names it, as it names every other thing it creates, and also
/// *titles* it — after the strip it taps, which is what makes arming a channel
/// that has no track yet produce something already recognisable rather than
/// `track1`.
#[derive(Debug, Encode, Decode)]
pub struct AddTrackRequest {
    /// The strip the track taps, or `None` for a lane with no tap at all —
    /// somewhere to put takes that is pointed at something later.
    pub target: Option<TrackTarget>,
    /// Where on that strip.
    ///
    /// [`Insertion::Unknown`] is replaced by the server with
    /// [`Insertion::default`], the finished signal as it leaves the strip, which
    /// is what a track wants when nobody has said otherwise. Note that it is
    /// *not* the point `Unknown` otherwise resolves to: the sentinel means "this
    /// was never written", and a caller that has genuinely not chosen is asking
    /// for the default rather than for the sentinel's own tap.
    pub insertion: Insertion,
}

/// Rename a track, or recolour it.
#[derive(Debug, Encode, Decode)]
#[musli(global)]
pub struct SetTrackConfigRequest {
    /// The track to configure.
    pub track_id: TrackId,
    /// Which setting is being changed.
    pub key: ConfigKey,
    /// What to store against it.
    pub value: Value,
}

/// Point a track at a different strip, or a different point on one.
///
/// All three together, because they are one question: where this track's signal
/// comes from and goes back to. Changing the strip without the channel fold in
/// the same breath would leave a stereo track briefly folded for a mono source.
///
/// Snippets already recorded are **not** moved or re-folded. What was captured
/// was captured somewhere, and rewriting where it came from would be the one
/// thing this feature never does to a take. They go on playing back, into
/// wherever the track now points.
#[derive(Debug, Encode, Decode)]
pub struct SetTrackTapRequest {
    /// The track to repoint.
    pub track_id: TrackId,
    /// The strip it now taps, or `None` to disconnect it from the one it was
    /// on. A detached lane keeps its takes and can be pointed at something
    /// else; see [`TrackUpdatedEvent::target`].
    pub target: Option<TrackTarget>,
    /// Where on that strip.
    pub insertion: Insertion,
    /// Which of the strip's channels reach which of the track's.
    /// [`ChannelMap::AUTO`] is the natural fold.
    pub channels: ChannelMap,
}

/// Point a track's playback somewhere other than the strip it taps.
///
/// `None` puts it back: a lane with no feed plays into its own tap, which is
/// what makes a take heard through exactly what it was recorded through and is
/// what every lane does until it is told otherwise.
#[derive(Debug, Encode, Decode)]
pub struct SetTrackFeedRequest {
    /// The track to repoint.
    pub track_id: TrackId,
    /// Where its playback is summed in, or `None` for its own tap.
    pub feed: Option<TrackFeed>,
}

/// Say what a track does with a take that does not fit where it feeds.
#[derive(Debug, Encode, Decode)]
pub struct SetTrackFoldRequest {
    /// The track to set it on.
    pub track_id: TrackId,
    /// What to do with a take whose recording is a different width.
    pub fold: Fold,
}

/// Arm a track, or disarm it.
///
/// See [`SetStripRecordRequest`] for the other half of the answer.
#[derive(Debug, Encode, Decode)]
pub struct SetTrackArmRequest {
    /// The track to arm or disarm.
    pub track_id: TrackId,
    /// Whether the track is armed.
    pub armed: bool,
}

/// Move a track's playback fader, mute it, or solo it.
///
/// All three together for the reason [`UpdateStateRequest`] carries them
/// together: they are one control, they are coalesced at knob rate, and a mute
/// that arrived without the gain beside it would restate the gain from before
/// the drag that is still in progress.
///
/// **A lane's mute and solo are the lane's own, not the tapped strip's.** They
/// used to be that strip's, on the argument that a lane plays back *into* one
/// and a second mute would be a second answer to one question. It is a different
/// question: silencing a channel takes what is live on it away as well, where
/// silencing a lane is about which of the takes are being listened to. So this
/// mutes the *playback*, at the lane's own fader, and the strip's mute is left
/// saying what it always said.
///
/// **Soloing a lane is muting the others**, and it stops there — it is a
/// question asked among lanes, where [`SoloConfig`]'s solo is asked across the
/// desk and carries dim, cue and solo safe with it. Two things called solo, and
/// the distance between them is why a lane's is applied at the lane's fader and
/// never reaches the mixer's.
#[derive(Debug, Encode, Decode)]
pub struct SetTrackStateRequest {
    /// The track to update.
    pub track_id: TrackId,
    /// A trim on playback, and the only level a lane has.
    pub gain: f32,
    /// Whether this lane's playback is silenced.
    pub muted: bool,
    /// Whether this lane is the one being listened to; every lane that is not
    /// soloed while any lane is plays nothing.
    pub soloed: bool,
}

/// Remove a track, and every take on it.
///
/// The files go too, once nothing names them. A track removed with takes still
/// on it is the only way recorded audio is ever deleted, which is why the
/// surface asks first.
#[derive(Debug, Encode, Decode)]
pub struct RemoveTrackRequest {
    /// The track to remove.
    pub track_id: TrackId,
}

/// Move a track within the tracks.
#[derive(Debug, Encode, Decode)]
pub struct ReorderTrackRequest {
    /// The track to move.
    pub track_id: TrackId,
    /// Where to move the track.
    pub delta: i32,
}

/// Slide a snippet along its lane.
///
/// Only along: a snippet cannot be dragged onto another track. What a take *is*
/// includes the strip it was captured from, and a take dropped onto another
/// lane would be a recording of one channel claiming to be a recording of
/// another.
#[derive(Debug, Encode, Decode)]
pub struct MoveSnippetRequest {
    /// The snippet to move.
    pub snippet_id: SnippetId,
    /// Where it now begins on the transport, in frames.
    pub at: u64,
    /// The lane it now sits in, or `None` to leave it where it is.
    ///
    /// A take dragged across lanes and one slid along its own are the same
    /// gesture — the hand does not change grip halfway — so they are one
    /// request rather than a move and a separate reassignment. `None` rather
    /// than restating the lane it is already in, so that the ordinary case
    /// cannot name the wrong one.
    pub track_id: Option<TrackId>,
}

/// Cut a snippet in two at a point on the transport.
///
/// Both halves go on naming the same file, at different offsets into it: the
/// recording is never rewritten, so a cut costs a row and nothing else, and a
/// cut in the wrong place is undone by removing one half and sliding the other
/// back. A cut outside the snippet does nothing rather than producing an empty
/// half.
///
/// The server names the second half, as it names everything it creates.
#[derive(Debug, Encode, Decode)]
pub struct CutSnippetRequest {
    /// The snippet to cut.
    pub snippet_id: SnippetId,
    /// Where to cut it, in frames from the start of the transport.
    pub at: u64,
}

/// Remove a snippet.
///
/// The file it named goes with it, unless another snippet still names it — which
/// is the ordinary case after a cut.
#[derive(Debug, Encode, Decode)]
pub struct RemoveSnippetRequest {
    /// The snippet to remove.
    pub snippet_id: SnippetId,
}

/// Play, stop, record or seek.
///
/// One endpoint for all four, because they are one control: they are mutually
/// exclusive edges on a single playhead, and four endpoints would be four ways
/// to arrive at a state that only one of them can be in.
#[derive(Debug, Encode, Decode)]
pub struct SetTransportRequest {
    /// What to do.
    pub command: TransportCommand,
}

/// Ask for a take's waveform, from `from` onwards.
///
/// Asked for rather than broadcast, and this is the one thing about a take that
/// is. A minute of stereo audio summarises to a couple of hundred kilobytes,
/// which is nothing beside the audio and a great deal beside every other event
/// here — pushing it on the four updates a second a take gets while it is being
/// recorded would be the wire carrying the same waveform over and over to say
/// that it had grown.
///
/// **`from` is what makes a take being recorded affordable to watch.** The lane
/// asks again every time the take grows, and asks only for the part it has not
/// got: a minute of recording costs one tail of a few hundred bytes per ask
/// rather than a summary that is a little longer every time.
///
/// Counted in buckets from the start of *this take*, not of the file it sits in.
/// After a cut both halves name one recording at different offsets, so a take is
/// only ever handed its own stretch of it — a half that drew the whole file
/// would be drawing audio it does not play.
/// Move a take up or down its lane's stack.
///
/// Where takes overlap only one can be heard, and this is what says which: the
/// top of the stack plays, and the lane draws in the same order so that what is
/// on top and what is heard are the same take.
///
/// A number of *places* rather than a place, which is the same choice a strip's
/// own reorder makes: the surface says "raise this", the server resolves it
/// against the lane as it currently stands, and two browsers pressing at once
/// cannot land on a contradiction.
#[derive(Debug, Encode, Decode)]
pub struct ReorderSnippetRequest {
    pub snippet_id: SnippetId,
    /// Places to move, positive towards the top. Past either end is refused
    /// rather than wrapped.
    pub delta: i32,
}

/// Pull one edge of a take in or out.
///
/// **Both edges are one request**, because they are one edit: a take is a
/// stretch of a recording, and moving either end of that stretch writes the same
/// three numbers. Pulling the *left* edge moves `at` and `offset` together —
/// the audio stays where it is and less of it is played — which is the whole
/// reason they cannot be sent separately: a request that moved one and not the
/// other would slide the take's audio along the timeline.
///
/// Bounded by the recording. A take may be pulled out to the whole of what was
/// recorded and no further, which is the thing the `recordings` table exists to
/// be able to answer.
#[derive(Debug, Encode, Decode)]
pub struct ResizeSnippetRequest {
    pub snippet_id: SnippetId,
    /// Where the take now begins on the transport, in frames.
    pub at: u64,
    /// Where in the recording it now starts.
    pub offset: u64,
    /// How much of the recording it now plays.
    pub len: u64,
}

/// Copy a take.
///
/// **The audio is not copied.** The new take names the same recording and plays
/// the same stretch of it; what differs is where it sits. That is the whole
/// point of a take being separate from its recording, and it is why this is a
/// request rather than something a client could assemble — the copy is a row the
/// server names.
#[derive(Debug, Encode, Decode)]
pub struct CopySnippetRequest {
    pub snippet_id: SnippetId,
    /// Where the copy begins on the transport, in frames.
    pub at: u64,
    /// The lane the copy lands in, or `None` for the one it was copied from.
    ///
    /// This is what a paste aims: a take copied from one lane is very often
    /// wanted on another, and the alternative — paste in place, then drag — is
    /// two gestures for one intention.
    pub track_id: Option<TrackId>,
}

/// Silence one take, or let it play again.
///
/// **Not an undoable edit**, unlike everything else that changes what a lane
/// plays: a mute is a switch, and the way back from one is to press it again.
/// The history is for edits that cannot be described by looking at the surface —
/// where a take was, how long it was, whether it existed at all.
#[derive(Debug, Encode, Decode)]
pub struct SetSnippetMuteRequest {
    /// The take to silence.
    pub snippet_id: SnippetId,
    /// Whether it is silenced.
    pub muted: bool,
}

/// Step back or forward through the history of take edits.
///
/// **The history is the server's**, so this carries nothing but a direction: a
/// client cannot work out what a step will do, which is exactly why it is not
/// held in one. Whatever the step turns out to be is reported *unattributed*,
/// like a creation — the browser that pressed has nothing in its model to
/// clobber and this is the only announcement it will get.
///
/// It covers takes: moving, resizing, cutting, copying and removing one, and
/// removing a lane with everything on it. Those are the edits that can lose
/// audio, and the reason the history holds a recording on the disk for as long
/// as a step could still bring it back. See `shared::Undo`.
#[derive(Debug, Encode, Decode)]
pub struct UndoRequest {
    /// `true` steps forward instead of back.
    pub redo: bool,
}

#[derive(Debug, Encode, Decode)]
pub struct SnippetPeaksRequest {
    /// The first bucket wanted, counted from the start of the take, **in
    /// buckets of the resolution below**.
    pub from: u32,
    /// One past the last bucket wanted, or `0` for the end of the take.
    ///
    /// **A lane draws the part of a take it can see**, and at five seconds
    /// across that is a sliver of an hour-long one. Without a far end, asking
    /// for a resolution fine enough to draw that sliver means being sent the
    /// whole hour at it.
    pub to: u32,
    /// The take whose waveform is wanted.
    pub snippet_id: SnippetId,
    /// The coarsest bucket the asker can draw with, in frames.
    ///
    /// **A summary is kept at several resolutions and this is which one is
    /// wanted.** A lane draws one column per pixel or so, so what it needs is
    /// decided by its zoom and by nothing else: at five seconds across a bucket
    /// of a hundred frames is a column, and at an hour across the same take
    /// wants buckets ten thousand times longer. Asking for the finest either way
    /// means a browser being sent a million buckets to throw all but two
    /// thousand of them away.
    ///
    /// The server answers with the coarsest level that is still at least this
    /// fine, and says which it gave in
    /// [`SnippetPeaksResponse::bucket`] — so a client compares the two rather
    /// than assuming, and starts again when they differ. `0` asks for the finest
    /// there is.
    pub bucket: u32,
}

/// How many frames one bucket of the **finest** waveform summary covers.
///
/// The timeline zooms to five seconds across, so on a wide screen one pixel of
/// lane is about a hundred frames at 48 kHz. Sixty-four is therefore a little
/// finer than the closest look anyone can take, which is what makes zooming in
/// stay honest: a lane folds buckets down to the columns it is drawing rather
/// than stretching a summary it has run out of.
///
/// Here rather than in the server that writes it, because **both ends have to
/// agree what resolution a request will be answered at**. A client asks in
/// buckets of the level it is about to be given, and works out which that is
/// with [`peak_bucket`] — the same arithmetic the server does. Two copies of it
/// would be a window asked for in one unit and answered in another.
pub const PEAK_BUCKET: u32 = 64;

/// How many resolutions a waveform summary is kept at.
///
/// Level `n` covers `PEAK_BUCKET << n` frames, so twelve of them reach from a
/// millisecond and a half up to about two and a half seconds a bucket — which
/// spans the whole of what the timeline zooms between (five seconds across to an
/// hour) with a level to spare at each end.
pub const PEAK_LEVELS: u32 = 12;

/// The resolution a summary is answered at for a client that wants a bucket of
/// `want` frames.
///
/// **The coarsest that is still at least as fine as asked for**, which is what
/// makes a zoomed-out lane cheap and a zoomed-in one sharp from the same
/// request. A `want` finer than [`PEAK_BUCKET`] answers the finest there is: the
/// drawing is then as good as the summary gets, which is the honest answer
/// rather than a refusal.
pub fn peak_level(want: u32) -> u32 {
    let want = u64::from(want.max(1));
    let mut level = 0;

    while level + 1 < PEAK_LEVELS && u64::from(PEAK_BUCKET) << (level + 1) <= want {
        level += 1;
    }

    level
}

/// How many frames a bucket covers at [`peak_level`] of `want`.
#[inline]
pub fn peak_bucket(want: u32) -> u32 {
    PEAK_BUCKET
        .checked_shl(peak_level(want))
        .unwrap_or(u32::MAX)
}

/// A take's waveform, from [`SnippetPeaksRequest::from`] onwards.
///
/// Empty for a take the server has no audio for, which is what a lane draws as a
/// flat block: the take is still there, still placed, and still removable.
#[derive(Debug, Encode, Decode)]
pub struct SnippetPeaksResponse {
    /// How many frames each pair covers.
    pub bucket: u32,
    /// How many channels are interleaved in the two runs below.
    pub channels: u8,
    /// Which bucket the runs below start at, counted from the start of the take.
    ///
    /// Echoed rather than assumed. A client appends what it is handed, so the two
    /// ends have to agree about where it goes: a reply that started somewhere
    /// else than was asked for — because the take was re-cut in between, say —
    /// is one to drop rather than to concatenate.
    pub first: u32,
    /// Which frame *of the recording* the first bucket below begins at.
    ///
    /// **Absolute, so the answer says what it is an answer about.** A client
    /// places a summary against the take's own `offset`, and the two are only
    /// the same thing if the take has not moved since it asked — which after a
    /// resize is exactly what it has done. Reported as a place in the recording,
    /// the arithmetic is one subtraction that cannot be stale: whatever the take
    /// now plays, this says where the drawing starts relative to it.
    ///
    /// It is also not simply the take's `offset`. A summary is stored per bucket
    /// over the whole recording, so the bucket a take starts inside began a
    /// little before the take did — up to `offset % bucket` frames — and drawing
    /// from the take's start puts the whole waveform that far to the right of
    /// the audio it summarises.
    pub origin: u64,
    /// The lowest and the highest sample in each bucket.
    ///
    /// Both rather than one absolute peak mirrored: a waveform drawn from `|p|`
    /// about the centre is symmetrical, which is a shape almost no real signal
    /// has, and asymmetry is exactly what a look at a waveform is for.
    pub min: Vec<f32>,
    pub max: Vec<f32>,
}

/// A DCA, as the server now holds it.
#[derive(Debug, Encode, Decode)]
pub struct DcaUpdatedEvent {
    /// The DCA being updated.
    pub dca_id: DcaId,
    /// The order of the DCA.
    pub order: u32,
    /// The gain every strip under it is scaled by.
    pub gain: f32,
    /// Whether the DCA is muted, which silences every strip under it.
    pub mute: bool,
    /// Whether the DCA is soloed, which is the same as soloing every strip
    /// under it.
    pub solo: bool,
    /// Whether the DCA is solo safe, which exempts every strip under it: one
    /// press to put a whole group of returns out of the way of an in-place solo.
    /// See [`SetSoloSafeRequest`].
    pub solo_safe: bool,
}

/// One of a DCA's configuration values, as the server now holds it.
#[derive(Debug, Encode, Decode)]
#[musli(global)]
pub struct DcaConfigUpdatedEvent {
    pub dca_id: DcaId,
    pub key: ConfigKey,
    pub value: Value,
}

/// A DCA has been removed.
#[derive(Debug, Encode, Decode)]
pub struct DcaRemovedEvent {
    /// The DCA being removed.
    pub dca_id: DcaId,
}

/// Update the order of a collection of DCAs.
#[derive(Debug, Encode, Decode)]
pub struct DcasOrderedEvent {
    /// DCA orders to update.
    pub orders: Vec<(DcaId, u32)>,
}

/// One strip has been put under a DCA, or taken back out.
#[derive(Debug, Encode, Decode)]
pub struct DcaAssignedEvent {
    /// The DCA whose membership changed.
    pub dca_id: DcaId,
    /// The strip that was assigned or unassigned.
    pub target: DcaTarget,
    /// Whether the strip is under this DCA now.
    pub assigned: bool,
}

/// Enable or disable spectrum analysis for a port.
#[derive(Debug, Encode, Decode)]
pub struct SetPortAnalyzeRequest {
    /// The port to update.
    pub port_id: PortId,
    /// Whether spectrum analysis should be enabled.
    pub analyze: bool,
}

/// Enable or disable spectrum analysis for a bus.
#[derive(Debug, Encode, Decode)]
pub struct SetBusAnalyzeRequest {
    /// The bus to update.
    pub bus_id: BusId,
    /// Whether spectrum analysis should be enabled.
    pub analyze: bool,
}

/// Enable or disable spectrum analysis for one source feeding a bus.
#[derive(Debug, Encode, Decode)]
pub struct SetBusInputAnalyzeRequest {
    /// The bus the link belongs to.
    pub bus_id: BusId,
    /// The input port the link is from.
    pub from_port: PortId,
    /// Whether spectrum analysis should be enabled.
    pub analyze: bool,
}

/// Set the pre/post-fader tap point for a port's meter (and its analyzer).
#[derive(Debug, Encode, Decode)]
pub struct SetPortMeterRequest {
    /// The port to update.
    pub port_id: PortId,
    /// Where the port meter (and spectrum) taps its signal.
    pub meter: Insertion,
}

/// Set the pre/post-fader tap point for a bus's meter (and analyzer).
#[derive(Debug, Encode, Decode)]
pub struct SetBusMeterRequest {
    /// The bus to update.
    pub bus_id: BusId,
    /// Where the bus meter (and spectrum) taps its signal.
    pub meter: Insertion,
}

/// The quietest an input trim can be set to, in decibels.
///
/// Trim corrects a source that arrives too hot or too quiet before it reaches
/// the channel strip. It is not a second fader and it never reaches for
/// silence, so it spans a symmetric range around unity.
pub const MIN_TRIM_DB: f32 = -24.0;

/// The loudest an input trim can be set to, in decibels. See [`MIN_TRIM_DB`].
pub const MAX_TRIM_DB: f32 = 24.0;

/// [`MIN_TRIM_DB`] as a linear gain.
///
/// Written out rather than converted, because a `powf` is not a `const fn` and
/// this has to be one. The pair is what [`clamp_trim`] compares against, so it
/// is checked against the conversion in `gain.rs`, where the knob that spans
/// them lives.
// The last digit is beyond what an `f32` distinguishes, and it is written out
// all the same: this is the value of the conversion it stands for, and it is
// kept whole so it can be read against `gain.rs` rather than against a rounding.
#[allow(clippy::excessive_precision)]
pub const MIN_TRIM: f32 = 0.063_095_734;

/// [`MAX_TRIM_DB`] as a linear gain. See [`MIN_TRIM`].
pub const MAX_TRIM: f32 = 15.848_932;

/// Coerce a linear trim gain into the supported range.
///
/// A trim arriving over the wire is not trusted to be in range, or even to be a
/// number, so anything unusable becomes unity, the trim that changes nothing.
#[inline]
pub fn clamp_trim(trim: f32) -> f32 {
    if trim.is_nan() {
        return 1.0;
    }

    trim.clamp(MIN_TRIM, MAX_TRIM)
}

/// Set the input trim of a port.
#[derive(Debug, Encode, Decode)]
pub struct SetPortTrimRequest {
    /// The port to update.
    pub port_id: PortId,
    /// The trim to apply, as a linear gain in [`MIN_TRIM`]..=[`MAX_TRIM`].
    pub trim: f32,
}

/// Set which of a port's channels are inverted.
///
/// The whole set at once rather than one channel per request, for the reason
/// [`UpdateStateRequest`] carries three values: what is stored is one number,
/// and a request naming a single channel would have to be resolved against a
/// copy of the rest that the sender might no longer agree with.
#[derive(Debug, Encode, Decode)]
pub struct SetPortPolarityRequest {
    /// The port to update.
    pub port_id: PortId,
    /// The channels to invert.
    pub polarity: Polarity,
}

/// Fully left: the right channel of a stereo target is silent.
pub const MIN_BALANCE: f32 = -1.0;

/// Fully right: the left channel of a stereo target is silent.
pub const MAX_BALANCE: f32 = 1.0;

/// Coerce a balance into the supported range, centring anything unusable.
#[inline]
pub fn clamp_balance(balance: f32) -> f32 {
    if balance.is_nan() {
        return 0.0;
    }

    balance.clamp(MIN_BALANCE, MAX_BALANCE)
}

/// The gain a `balance` applies to one of the two channels it sits between.
///
/// Turning towards one side attenuates the other and leaves the side turned
/// towards at unity, so moving the control never makes the signal louder than
/// it already was. Channels beyond a stereo pair are left alone, there is no
/// meaningful "side" for them to be on.
#[inline]
pub fn balance_gain(balance: f32, channel: usize) -> f32 {
    match channel {
        0 => (1.0 - balance).min(1.0),
        1 => (1.0 + balance).min(1.0),
        _ => 1.0,
    }
}

/// Set the balance of a stereo port.
#[derive(Debug, Encode, Decode)]
pub struct SetPortBalanceRequest {
    /// The port to update.
    pub port_id: PortId,
    /// The balance to apply, in [`MIN_BALANCE`]..=[`MAX_BALANCE`].
    pub balance: f32,
}

/// Set the balance of a bus, across its own channels.
#[derive(Debug, Encode, Decode)]
pub struct SetBusBalanceRequest {
    /// The bus to update.
    pub bus_id: BusId,
    /// The balance to apply, in [`MIN_BALANCE`]..=[`MAX_BALANCE`].
    pub balance: f32,
}

/// Set the balance of one source feeding a bus.
#[derive(Debug, Encode, Decode)]
pub struct SetBusInputBalanceRequest {
    /// The bus the link belongs to.
    pub bus_id: BusId,
    /// The input port the link is from.
    pub from_port: PortId,
    /// The balance to apply, in [`MIN_BALANCE`]..=[`MAX_BALANCE`].
    pub balance: f32,
}

/// Set the pre/post-fader tap point for a bus input's meter (and its analyzer).
#[derive(Debug, Encode, Decode)]
pub struct SetBusInputMeterRequest {
    /// The bus the link belongs to.
    pub bus_id: BusId,
    /// The input port the link is from.
    pub from_port: PortId,
    /// Where the link meter (and spectrum) taps its signal.
    pub meter: Insertion,
}

/// Set which source channels feed which channels of the bus.
#[derive(Debug, Encode, Decode)]
pub struct SetBusInputChannelsRequest {
    /// The bus the link belongs to.
    pub bus_id: BusId,
    /// The input port the link is from.
    pub from_port: PortId,
    /// The channel assignment to set.
    pub channels: ChannelMap,
}

/// Set which bus channels feed which channels of a destination port.
#[derive(Debug, Encode, Decode)]
pub struct SetBusOutputChannelsRequest {
    /// The bus the link belongs to.
    pub bus_id: BusId,
    /// The output port the link is to.
    pub to_port: PortId,
    /// The channel assignment to set.
    pub channels: ChannelMap,
}

/// Set which source channels feed which channels of an output port, straight,
/// with no bus in between. See [`PortOutputUpdatedEvent`].
///
/// The whole of what a direct out is, so this makes one and breaks one: a map
/// that assigns nothing delivers nothing, exactly as it does for a bus's own
/// destination.
#[derive(Debug, Encode, Decode)]
pub struct SetPortOutputChannelsRequest {
    /// The input port the signal is taken from.
    pub from_port: PortId,
    /// The output port it is delivered to.
    pub to_port: PortId,
    /// The channel assignment to set.
    pub channels: ChannelMap,
}

/// Set the point a direct out reads its source strip at.
///
/// The same question [`SetBusInputInsertionRequest`] asks of a send, asked of
/// the link that has no bus in it; see [`DIRECT_OUT_INSERTION`] for what one
/// reads until this is sent.
#[derive(Debug, Encode, Decode)]
pub struct SetPortOutputInsertionRequest {
    /// The input port the signal is taken from.
    pub from_port: PortId,
    /// The output port it is delivered to.
    pub to_port: PortId,
    /// Where the route reads the source, relative to the source's fader.
    pub insertion: Insertion,
}

/// Set the pre/post-fader point a bus input reads its source at.
#[derive(Debug, Encode, Decode)]
pub struct SetBusInputInsertionRequest {
    /// The bus the link belongs to.
    pub bus_id: BusId,
    /// The input port the link is from.
    pub from_port: PortId,
    /// Where the route reads the source, relative to the source's fader.
    pub insertion: Insertion,
}

/// Instantiate a plugin at the end of one of a host's two chains.
#[derive(Debug, Encode, Decode)]
pub struct AddPluginRequest {
    /// The chain host to add the plugin to.
    pub host: ChainHost,
    /// Which builtin plugin to instantiate.
    pub kind: PluginKind,
    /// Which of the host's two chains to put it in.
    pub insertion: Insertion,
    /// The gap within that side's chain to put it in, addressed exactly as
    /// [`PlacePluginRequest::position`] is: an add is made from the same
    /// gaps a drop is, so the two name a place the same way. A position past
    /// the end of that side appends, which is what a request that has no
    /// opinion sends.
    pub position: u32,
}

/// Remove a plugin and everything it had configured.
#[derive(Debug, Encode, Decode)]
pub struct RemovePluginRequest {
    /// The chain host the plugin belongs to.
    pub host: ChainHost,
    /// The plugin to remove.
    pub plugin_id: PluginId,
}

/// What a drop does with the plugin it is carrying.
///
/// An enum rather than a `copy` flag because it is the whole meaning of the
/// gesture, and the two answers are not "the normal one and a variation": a
/// move leaves the source chain shorter and a copy leaves it exactly as it was,
/// which is a different edit to a different host.
/// Serialized as the word for it, like [`PluginKind`], so a wire capture says
/// which of the two a drop was without a discriminant to look up.
#[derive(Debug, Encode, Decode, Clone, Copy, PartialEq, Eq)]
pub enum Transfer {
    /// Take it out of the chain it is in.
    #[musli(Text, name = "move")]
    Move,
    /// Leave it where it is and instantiate another like it. The copy is a new
    /// plugin with its own identifier, carrying every setting the original had.
    #[musli(Text, name = "copy")]
    Copy,
}

/// Put a plugin in an exact gap of an exact chain.
///
/// One request for every drop there is, because a drop is one gesture: the gaps
/// either side of a fader, the two chains of one host, and the chain of any
/// other host are all just *places*, and having a separate request for the ones
/// that happen to stay put would mean the client deciding which kind of edit it
/// had made before it could send it.
#[derive(Debug, Encode, Decode)]
pub struct PlacePluginRequest {
    /// The chain host the plugin is in now.
    pub from: ChainHost,
    /// The plugin being placed.
    pub plugin_id: PluginId,
    /// The chain host it is to end up in, which may be the one it is in.
    pub to: ChainHost,
    /// Which side of `to`'s fader to place it on.
    pub insertion: Insertion,
    /// The gap within that side's chain, addressed as it is on screen: before
    /// the dragged plugin is taken out of it, when it is coming out of that
    /// same side. This makes every visible gap an addressable destination.
    pub position: u32,
    /// Whether the plugin moves or is copied.
    pub transfer: Transfer,
}

/// Bypass or engage a plugin, leaving it in its chain either way.
#[derive(Debug, Encode, Decode)]
pub struct SetPluginEnabledRequest {
    /// The chain host the plugin belongs to.
    pub host: ChainHost,
    /// The plugin to update.
    pub plugin_id: PluginId,
    /// Whether the plugin should process.
    pub enabled: bool,
}

/// Move a plugin between the host's pre-fader and post-fader chains.
#[derive(Debug, Encode, Decode)]
pub struct SetPluginInsertionRequest {
    /// The chain host the plugin belongs to.
    pub host: ChainHost,
    /// The plugin to update.
    pub plugin_id: PluginId,
    /// Which chain it should sit in.
    pub insertion: Insertion,
}

/// Key a plugin's detector off another port, or off its own signal again.
///
/// Not a setting, though it looks like one from the outside. Every plugin
/// parameter is a number inside a range its descriptor declares, and this names
/// a port; giving it its own request is what keeps the descriptor honest about
/// what a parameter is.
#[derive(Debug, Encode, Decode)]
pub struct SetPluginSidechainRequest {
    /// The chain host the plugin belongs to.
    pub host: ChainHost,
    /// The plugin to update.
    pub plugin_id: PluginId,
    /// The link to make. [`Sidechain::NONE`] breaks it, keying the plugin off
    /// its own input again, which is what every plugin does until told
    /// otherwise.
    pub sidechain: Sidechain,
}

/// Choose which of a plugin's outputs carries on down the chain it sits in.
///
/// A plugin's main output is the block it was handed, processed in place, and
/// that is what the next slot reads unless this says otherwise. Pointing the
/// chain at another output is what turns a reverb in an insert into a reverb in
/// a *send*: the slot after it sees the reverberation alone, and the signal that
/// caused it is left behind.
///
/// Separate from [`SetPluginTapRequest`] because it answers a different
/// question. This one is about the run the plugin is in; that one is about
/// leaving it.
#[derive(Debug, Encode, Decode)]
pub struct SetPluginOutputRequest {
    /// The chain host the plugin belongs to.
    pub host: ChainHost,
    /// The plugin to update.
    pub plugin_id: PluginId,
    /// Which output continues down the chain. An index the plugin's descriptor
    /// does not declare is refused, which leaves the main output carrying on as
    /// it always did.
    pub output: u8,
}

/// Whether the chain carries on with what one plugin produced.
///
/// **On is what a plugin in a chain means**, and off is the other thing an
/// effect can be: one that runs on the signal and hands the result somewhere
/// else entirely, leaving the strip carrying what it was carrying. A reverb with
/// this off and its wet output tapped into a pair of speakers is a *send*, and
/// nothing on the strip it sits on is any wetter for it.
///
/// Not the same question as [`SetPluginOutputRequest`], which asks *which* of
/// several outputs the chain reads: that one moves what the chain carries on
/// with, this one says whether it carries on with any of it. A plugin with one
/// output has no answer to the first and the same answer to this as any other.
///
/// It is not a bypass either: the plugin runs, its detector reads, its taps
/// deliver and its analyzer draws. What changes is the one thing this names.
#[derive(Debug, Encode, Decode)]
pub struct SetPluginInChainRequest {
    /// The chain host the plugin belongs to.
    pub host: ChainHost,
    /// The plugin to update.
    pub plugin_id: PluginId,
    /// Whether the chain carries on with what it produced.
    pub in_chain: bool,
}

/// Deliver one of a plugin's outputs to an output port, or stop delivering it.
///
/// Shaped like [`SetBusOutputChannelsRequest`], because it is the same kind of
/// edit: the link exists once it has been named, and what decides whether
/// anything actually reaches the destination is the map. [`ChannelMap::NONE`]
/// assigns nothing and so breaks the tap, exactly as unticking the last cell of
/// a bus output row does.
#[derive(Debug, Encode, Decode)]
pub struct SetPluginTapRequest {
    /// The chain host the plugin belongs to.
    pub host: ChainHost,
    /// The plugin to update.
    pub plugin_id: PluginId,
    /// Which of the plugin's outputs is being routed.
    pub output: u8,
    /// The output port it is delivered to.
    pub to_port: PortId,
    /// Which of the plugin's channels reach which of the port's.
    pub channels: ChannelMap,
}

/// Set one of a plugin's settings.
#[derive(Debug, Encode, Decode)]
#[musli(global)]
pub struct SetPluginSettingRequest<'de> {
    /// The chain host the plugin belongs to.
    pub host: ChainHost,
    /// The plugin to update.
    pub plugin_id: PluginId,
    /// The parameter key, as named by the plugin's descriptor.
    pub key: &'de str,
    /// The value to store.
    pub value: Value,
}

/// Incrementally configure one rendered analyzer view.
#[derive(Debug, Encode, Decode)]
#[musli(global)]
pub struct SetAnalyzerSettingRequest<'de> {
    /// Browser-local identifier for the component publishing this requirement.
    pub view_id: u32,
    /// A single-target analyzer, such as the plot inside an equalizer, requests
    /// live spectrum data without changing that target's persistent RTA toggle.
    pub target: Option<SampleTarget>,
    /// Where on that target's strip to tap.
    ///
    /// The view's own, not the strip's: a plugin's analyzer has to read where
    /// the plugin sits, which is not where the strip's meter reads and does not
    /// follow it when it moves. Without this a pre-fader effect is drawn over a
    /// spectrum taken after itself, the fader and the post-fader chain, and
    /// goes silent the moment the strip is muted, though the signal it is
    /// shaping never did.
    pub insertion: Insertion,
    /// Normalized by the backend using the same structural key parser as plugin
    /// settings.
    pub key: &'de str,
    /// The requested value. Currently `bands` is an integer.
    pub value: Value,
}

/// Stop considering a rendered analyzer view's requirements.
#[derive(Debug, Encode, Decode)]
pub struct RemoveAnalyzerViewRequest {
    pub view_id: u32,
}

/// Say that a rendered view is reading what one plugin's outputs are producing.
///
/// An output nothing carries on with and nothing taps is not computed at all,
/// so its meter reads the silence it is producing — which is the honest answer
/// until somebody is looking at the bar. This is what asks for those outputs to
/// be rendered anyway, for exactly as long as something draws them: the same
/// transient per-view shape as [`SetAnalyzerSettingRequest`], because it is the
/// same kind of requirement — the picture needs the signal, and only while it
/// is on screen.
#[derive(Debug, Encode, Decode)]
pub struct SetPluginOutViewRequest {
    /// Browser-local identifier for the component publishing this requirement.
    pub view_id: u32,
    /// The chain host the plugin belongs to.
    pub host: ChainHost,
    /// The plugin whose outputs the view is reading.
    pub plugin_id: PluginId,
}

/// Stop rendering outputs for one view's sake.
#[derive(Debug, Encode, Decode)]
pub struct RemovePluginOutViewRequest {
    pub view_id: u32,
}

/// Store one application-level JSON configuration value.
#[derive(Debug, Encode, Decode)]
#[musli(global)]
pub struct SetConfigRequest {
    /// Which setting is being stored: `layout`, or `window[0x1f]` for one
    /// window of the workspace.
    ///
    /// A [`ConfigKey`] rather than a string, so the set of names is closed and a
    /// key naming a window is *navigable*: the server keys a row by it and every
    /// reader asks [`window_of`] what it names rather than matching on text.
    pub key: ConfigKey,
    /// What is stored against it, interpreted by the component that owns the
    /// key: every one of these is a versioned envelope, decoded straight out of
    /// the value with `api::ValueExt::decode`.
    pub value: Value,
    /// Whether this is a setting for the machine or for the session the client
    /// has joined. A session setting sent by a client that has joined nothing
    /// is dropped: there is nowhere to put it.
    pub scope: ConfigScope,
}

/// Forget one application-level configuration value.
///
/// Distinct from storing an empty one: what this says is that there is no such
/// setting any more, which is what a window nobody can ever open again is. A
/// row left behind instead would be read back on the next join and put the
/// window on the workspace it was removed from.
#[derive(Debug, Encode, Decode)]
pub struct RemoveConfigRequest {
    pub key: ConfigKey,
    pub scope: ConfigScope,
}

/// Ask what one keyed table's row actually holds.
///
/// **Asked for rather than broadcast**, the way a take's waveform is and for a
/// related reason: every one of these rows is already on the wire as the typed
/// events that carry the model, and sending the stored form of them beside it
/// would be the same desk stated twice. What this answers is the question the
/// model cannot: not what livemix is doing, but what it has *written down*.
#[derive(Debug, Encode, Decode)]
pub struct RawConfigRequest {
    pub target: RawTarget,
}

/// One stored setting: the key it is keyed by, and the payload kept against it.
#[derive(Debug, Encode, Decode)]
#[musli(global)]
pub struct RawEntry {
    pub key: ConfigKey,
    pub value: Value,
}

/// What [`RawConfigRequest`] found.
///
/// An answer for a row that is not there at all is [`Self::present`] false with
/// no entries, which is a different thing from a row with nothing written in it:
/// the first is a strip that has been removed under the window showing it, the
/// second is one whose every setting is still its default.
#[derive(Debug, Encode, Decode)]
#[musli(global)]
pub struct RawConfigResponse {
    /// Whether the thing being asked about is still there.
    pub present: bool,
    /// Its rows, in key order.
    pub entries: Vec<RawEntry>,
}

/// Create a session.
///
/// Carries nothing: a session is named and coloured after the fact, exactly as
/// a bus is, and the server picks a name that is not already taken.
#[derive(Debug, Encode, Decode)]
pub struct AddSessionRequest;

/// The one response in the API that is not [`Empty`]: whoever made a session is
/// about to join it, and the identifier is not something they could work out
/// from the events that follow.
#[derive(Debug, Encode, Decode)]
pub struct AddSessionResponse {
    pub session_id: SessionId,
}

/// Store one of a session's configuration values: its name, or one of its two
/// colours.
#[derive(Debug, Encode, Decode)]
#[musli(global)]
pub struct SetSessionConfigRequest {
    /// The session to configure. Not necessarily the one the client is in:
    /// every session is editable from the picker.
    pub session_id: SessionId,
    /// Which setting is being changed.
    pub key: ConfigKey,
    /// What to store against it.
    pub value: Value,
}

/// Put one made thing — a mixer, a control surface — into another session.
///
/// **The one write that names a session other than the one the client is
/// looking through**, and it is deliberately not [`SetConfigRequest`] with a
/// session on it: what a client may put in somebody else's session is one
/// arrangement under an identifier the *server* settles, not any key it can
/// spell. See [`SessionItem`] for why those two things and nothing else.
///
/// A **copy** is this alone; a **move** is this and then the ordinary unmaking
/// of the one here, in that order and only if this one landed — otherwise a
/// session removed between the press and the write would take the arrangement
/// with it. Which is why there is an answer at all.
#[derive(Debug, Encode, Decode)]
#[musli(global)]
pub struct SendToSessionRequest {
    /// Where it is going. A session that is no longer there is answered rather
    /// than refused; see [`SendToSessionResponse`].
    pub session_id: SessionId,
    /// What is being sent, under the identifier it has here. That identifier is
    /// a *preference*: the session it is going to may already have one by that
    /// name — every session's shipped mixer is `mix[0x1]` — and the server
    /// draws another rather than writing over what is there.
    pub item: SessionItem,
    /// Its arrangement, exactly as the sender has it stored.
    ///
    /// Sent rather than read out of the sender's own session, so that this says
    /// the whole of what it does: nothing here looks at where the item came
    /// from, and a client sending one it has just built is doing the same thing
    /// as one sending a mixer it has had for a week.
    pub value: Value,
}

/// Where the item landed, or that it did not.
#[derive(Debug, Encode, Decode)]
pub struct SendToSessionResponse {
    /// The same kind of thing under the identifier it was actually stored as,
    /// which is the one it asked for unless that was taken.
    ///
    /// `None` when there is no such session any more, which is the answer a
    /// move has to wait for: unmaking the one here first would be an
    /// arrangement that is now nowhere.
    pub landed: Option<SessionItem>,
}

/// Remove a session, and everything it was showing with it.
#[derive(Debug, Encode, Decode)]
pub struct RemoveSessionRequest {
    /// The session to remove. [`SessionId::DEFAULT`] is refused: it is what
    /// clients in the removed session fall back to.
    pub session_id: SessionId,
}

/// Join a session, leaving whichever one the client was in.
#[derive(Debug, Encode, Decode)]
pub struct JoinSessionRequest {
    /// The session to join. A session that does not exist joins the default
    /// one instead, so a stale choice remembered by a browser still connects.
    pub session_id: SessionId,
}

/// Write the graph's forced quantum and rate now, once.
///
/// Deliberately not a configuration value: what is stored is what livemix
/// *wants* (see [`GraphConfig`]), while this is the act of imposing it. A
/// client that has enforcement switched off still needs a way to say "now", and
/// one that has it on needs a way to hand the graph back.
///
/// **Both in one request because they are one gesture.** Apply means "make the
/// clock match what is selected", and each write re-drives every driver in the
/// graph — so two requests would be two re-drives for one press, with a moment in
/// between where half of what was asked for is in force. The endpoint is still
/// named for the quantum, which is the field it started with.
#[derive(Debug, Encode, Decode)]
pub struct ForceQuantumRequest {
    /// The quantum to force, or `None` to release the graph so it negotiates
    /// its own again.
    pub quantum: Option<u32>,
    /// The rate to force, or `None` to release it likewise.
    ///
    /// `default` so that a client built before the rate could be asked for goes
    /// on being understood — its request says nothing here, which is exactly what
    /// "leave the rate alone" is spelled as.
    #[musli(default)]
    pub rate: Option<u32>,
}

/// Wait for the next thing a controller sends, and map it onto a control.
///
/// The address itself. It was the address's *text* for a while, on the argument
/// that one spelling doing every job cannot drift from itself — which was
/// exactly backwards, since the spelling was hand-parsed at both ends and the
/// two ends drifted. See [`crate::control`].
#[derive(Debug, Encode, Decode)]
#[musli(global)]
pub struct SetMidiLearnRequest {
    /// The control to map onto, or `None` to stop waiting.
    ///
    /// Sending another arms that one instead: somebody who right-clicks a second
    /// control has changed their mind, and two things waiting for one message is
    /// one of them getting it for reasons nobody could predict.
    #[musli(default)]
    pub control: Option<ControlAddress>,
}

/// How long an arming lasts before it lapses, in milliseconds.
///
/// Long enough to reach the hardware and move something, short enough that a
/// desk somebody walked away from is not still waiting. A controller sends
/// a clock twenty-four times a beat, so "until something arrives" is not a
/// timeout at all — it is the next tick.
///
/// **Here rather than only on the server, because both ends have to keep it.**
/// The server checks it on the way out of an arming, which is right there and
/// wrong for a browser: nothing asks on a desk with no controller plugged in, so a
/// control armed and walked away from would go on saying it was waiting for
/// something that is never going to send anything. So the browser runs the same
/// clock over its own copy — started when it hears, a few milliseconds after the
/// server's, which is the safe direction for the two to differ in.
pub const MIDI_LEARN_TIMEOUT_MS: u64 = 30_000;

/// What livemix is waiting to learn, if anything.
///
/// Broadcast so that a browser can draw the control as waiting — and so that a
/// *second* browser can, which is the reason the arming lives on the server at
/// all. See `livemix::shared::midi`.
#[derive(Debug, Default, Clone, PartialEq, Eq, Encode, Decode)]
pub struct MidiLearnEvent {
    /// The control being learned, or `None` for nothing.
    #[musli(default)]
    pub control: Option<ControlAddress>,
}

/// Tell every MIDI destination to stop, now.
///
/// **An act rather than a setting**, which is why it carries nothing, stores
/// nothing, and is answered by no event. Livemix keeps a note of what each route
/// has left sounding and finishes it when the path closes, and this is for every
/// case that record cannot cover: a device unplugged mid-note, a message dropped
/// on a link, a synth holding something livemix never sent. So it says stop
/// unconditionally rather than releasing what it believes is playing — releasing
/// a belief that is wrong sends nothing at all, in exactly the case somebody is
/// pressing this.
#[derive(Debug, Encode, Decode)]
pub struct MidiPanicRequest;

/// Stop this server and start it again from the executable on disk.
///
/// The one way a stored setting the server acts on at *startup* is ever applied,
/// which today means the address it listens on. Deliberately a request of its
/// own rather than something writing [`ServerConfig`] implies: the browser
/// asking for it is connected through the very socket the restart closes, so it
/// has to be able to store the address, read the warning about where that leaves
/// it, and then ask, in that order, with a press in between.
///
/// The same thing the tray's Restart does, and the same thing it means: nothing
/// is reported back, because the report would have to travel down a socket that
/// is being closed.
#[derive(Debug, Encode, Decode)]
pub struct RestartRequest;

/// Show the server's log directory in its own machine's file browser.
///
/// **Asked of the server because only the server can do it.** A browser cannot
/// open a folder, and the folder is not on the browser's machine in any case —
/// livemix is reachable over the network, so "open my logs" is a request about
/// the host the mixer is running on. The path is reported in
/// [`ServerEvent::logs`] so a page that is *not* on that machine can still read
/// where to look.
///
/// Nothing is reported back beyond the request having been passed on: a file
/// browser is launched and not waited for, exactly as the tray's own entry does
/// it.
#[derive(Debug, Encode, Decode)]
pub struct OpenLogsRequest;

/// How serious one line of the log is.
///
/// **Ordered by severity, most severe first**, so "at least this serious" is one
/// comparison (`entry.level <= chosen`) rather than a table. That is the
/// opposite of `tracing::Level`'s own ordering, which puts `TRACE` lowest
/// because it orders by *verbosity*; the filter a reader sets is about severity,
/// and the type it is compared with should say so.
///
/// No `Unknown` sentinel, unlike the enums stored in a column: nothing writes
/// one of these down. A level is read off a `tracing` event and put straight on
/// the wire, so there is no row that could come back holding a level this build
/// has never heard of.
#[derive(Debug, Default, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LogLevel {
    #[musli(Text, name = "error")]
    Error,
    #[musli(Text, name = "warn")]
    Warn,
    #[musli(Text, name = "info")]
    #[default]
    Info,
    #[musli(Text, name = "debug")]
    Debug,
    #[musli(Text, name = "trace")]
    Trace,
}

impl LogLevel {
    /// Every level, most serious first, which is the order a filter offers them
    /// in: the answers below one are the ones it also lets through.
    pub const ALL: [LogLevel; 5] = [
        LogLevel::Error,
        LogLevel::Warn,
        LogLevel::Info,
        LogLevel::Debug,
        LogLevel::Trace,
    ];

    /// What this level is called where a name is wanted rather than a
    /// translation: the `data-level` a browser test reads, and the word the
    /// stylesheet colours a row by.
    ///
    /// The same spelling as the wire name, and deliberately not a translated
    /// one — `WARN` is what the log file says and what everything that reads a
    /// log expects.
    pub const fn key(self) -> &'static str {
        match self {
            LogLevel::Error => "error",
            LogLevel::Warn => "warn",
            LogLevel::Info => "info",
            LogLevel::Debug => "debug",
            LogLevel::Trace => "trace",
        }
    }
}

/// One line the running server has logged.
///
/// The same four things a line in the log file carries — when, how serious,
/// which part of livemix said it, and what it said — because a page showing
/// anything else would be a second, disagreeing account of the same run.
#[derive(Debug, Clone, PartialEq, Encode, Decode)]
pub struct LogEntry {
    /// Where this line falls in the run, counted from one.
    ///
    /// **What a client asks *after*.** Not the timestamp: two lines can share a
    /// millisecond, and a clock that steps backwards would then hide whatever it
    /// stepped over.
    pub seq: u64,
    /// When it was logged, in milliseconds since the Unix epoch.
    ///
    /// The server's clock, since it is the server's log. Rendered in the
    /// reader's own zone by the browser, which is the one end that knows what
    /// that is.
    pub at: u64,
    pub level: LogLevel,
    /// Which part of livemix said it: `livemix::audio`, `livemix::web`. The
    /// `tracing` target, which is also what `RUST_LOG` names.
    pub target: String,
    /// The line itself, with any fields the event carried appended to it.
    pub message: String,
}

/// Ask for whatever the running server has logged since [`LogsRequest::after`].
///
/// **Asked for rather than broadcast**, like a take's waveform and unlike
/// everything that makes up the model. Two reasons, and the second is the one
/// that settles it:
///
/// - Nobody is reading the log most of the time, and a line pushed to every
///   connected browser to be dropped is the wire carrying a diagnostic nothing
///   asked about.
/// - **A broadcast log can feed itself.** Sending to a socket is something that
///   can fail, and a failure is something livemix logs; a log line that causes a
///   send would then cause a line. Polling breaks that: what a poll writes lands
///   in the ring for the *next* poll, and the next poll happens because a timer
///   said so rather than because a line was written.
#[derive(Debug, Encode, Decode)]
pub struct LogsRequest {
    /// The last sequence the asker already holds; `0` for everything kept.
    pub after: u64,
}

/// The tail of the log, and what is no longer in it.
#[derive(Debug, Default, Encode, Decode)]
pub struct LogsResponse {
    /// Every kept line after the sequence asked for, oldest first.
    pub entries: Vec<LogEntry>,
    /// How many lines after that sequence the server no longer keeps.
    ///
    /// The ring is a tail; the file is the whole run. This is the difference,
    /// and it is what lets a page say so rather than quietly beginning
    /// mid-sentence. Asking from `0` answers with everything this run has
    /// already rotated out.
    pub missed: u64,
    /// The sequence this run has reached — one past its newest line.
    ///
    /// Reported even when nothing is being sent, because it is what tells a
    /// **restarted server** from a quiet one: a client whose `after` is beyond
    /// this is holding another process's log and starts over. Nothing else
    /// says so — a reconnect looks the same either way.
    pub next: u64,
}

/// How many bytes of one message are kept.
///
/// Everything a controller sends is three bytes or fewer, so this only ever bites
/// on a sysex — a dump that can run to kilobytes, of which the head is what
/// somebody comparing against a manual reads. The true length rides along
/// ([`MidiEvent::len`]), so a truncated message says it is one rather than
/// quietly reading as a short one.
pub const MIDI_EVENT_BYTES: usize = 16;

/// One MIDI message a device on this desk sent.
///
/// The bytes and not a reading of them: what a monitor is *for* is being
/// believed, and a line that had already been interpreted on the way here would
/// be one where a fault in the interpreting is invisible. [`MidiMessage::read`]
/// is what turns them into a line, and the server folds the same messages
/// through the same function — see [`MidiSource::state`].
#[derive(Debug, Clone, PartialEq, Encode, Decode)]
pub struct MidiEvent {
    /// Where this message falls in the run, counted from one. What a client
    /// asks *after*, for the reason [`LogEntry::seq`] is.
    pub seq: u64,
    /// When it arrived, in milliseconds since the Unix epoch — the server's
    /// clock, rendered in the reader's zone by the browser.
    pub at: u64,
    /// Which **controller** read it, which is what the log is grouped and filtered
    /// by.
    ///
    /// **Recorded as the message arrives, not worked out when it is drawn.** A
    /// port joined to two controllers is written down twice, once for each,
    /// because each genuinely read it its own way — and rewiring afterwards
    /// must not rewrite what the log says happened.
    pub controller: ControllerId,
    /// Which port it came in on, or [`PortId::EMPTY`] for a controller fed over a
    /// link, which has no port of this desk at all.
    ///
    /// **On the line as well as the controller**, which is what answers *why is
    /// nothing arriving* on a controller heard on two ports: the row says the
    /// controller, and this says which of its ears is speaking.
    pub port: PortId,
    /// The message, up to [`MIDI_EVENT_BYTES`] of it.
    pub data: Vec<u8>,
    /// How long it actually was, which is [`MidiEvent::data`]'s length for
    /// everything but a truncated sysex.
    pub len: u32,
}

/// What one control of one source is doing now.
///
/// The last message that named it, folded — so a knob's row is where the knob
/// is, and a key's row says whether it is still down.
#[derive(Debug, Clone, PartialEq, Encode, Decode)]
pub struct MidiState {
    pub control: MidiControl,
    /// Which of the controller's ears this control came in on; see
    /// [`MidiEvent::port`], which carries it for the same reason.
    pub port: PortId,
    /// Where it is. `0..=127`, or `0..=16383` about [`BEND_CENTRE`] for a bend.
    pub value: i32,
    /// Whether it is down. Only ever true of a note; see
    /// [`MidiMessage::Voice::held`].
    pub held: bool,
    /// When it last moved.
    pub at: u64,
}

/// One source, and what it is doing.
///
/// **A source is a controller**, which is what a mapping names and what a person
/// thinks they own. It was a device, and then a control port; a port is neither
/// of those — one keyboard read as raw by one controller and as MCU by another is
/// one port and two rows here, because they are two things that read it, and a
/// controller heard on two ports is one row rather than two halves of one keyboard
/// filed apart.
#[derive(Debug, Clone, PartialEq, Encode, Decode)]
pub struct MidiSource {
    pub controller: ControllerId,
    /// What to call it, resolved by the server: what the controller is named, so a
    /// source whose controller has since been removed still says which one it was.
    pub label: String,
    /// How many messages it has sent this run, including the ones that have
    /// rolled out of the log.
    pub count: u64,
    /// When it last said anything.
    pub at: u64,
    /// Every control it has touched, in control order rather than in the order
    /// they were touched: a table that reordered itself as a controller was played
    /// is one nobody can read a value off.
    pub state: Vec<MidiState>,
}

/// Ask for whatever a device has sent since [`MidiMonitorRequest::after`].
///
/// **Asked for rather than broadcast**, exactly like [`LogsRequest`] and for the
/// first of its two reasons: nobody is watching MIDI traffic most of the time,
/// and a controller with a clock on it sends twenty-four messages a beat that every
/// connected browser would then be handed to drop. The self-feeding argument is
/// the log's alone — a message is something a *device* sent, so nothing here can
/// cause one.
#[derive(Debug, Encode, Decode)]
pub struct MidiMonitorRequest {
    /// The last sequence the asker already holds; `0` for everything kept.
    pub after: u64,
}

/// Forget where one controller's controls are, leaving every message it sent in
/// the log.
///
/// **The other half of a clear, and they are different questions.** The log is
/// the tail of what arrived; the state is the fold saying where every control
/// is *now*. One press used to wipe both, which meant somebody who wanted a
/// controller's stale rows gone had to throw away the evidence of how they got
/// there.
///
/// **It cannot touch the ring**, and that is the trap worth naming: the log's
/// `oldest` moves for exactly one reason, a message evicted to make room, and a
/// clear that reached into the ring here would open a hole in it and be counted
/// as messages the desk could no longer keep. See
/// [`ClearMidiMonitorResponse`], where the same slip has its other home.
#[derive(Debug, Encode, Decode)]
pub struct ClearControllerStateRequest {
    pub controller: ControllerId,
}

/// Throw away everything the desk has kept about what its devices have sent.
///
/// **Asked of the desk rather than done in the window, because that is where
/// the log lives.** A window that cleared only itself would fill straight back
/// up from the ring on the next poll, and a second window would never have
/// noticed — so the only clear that means anything is the desk's own.
///
/// A clear is not a roll: what it throws away was thrown away on purpose, so
/// [`MidiMonitorResponse::missed`] must not go on to report it as messages the
/// desk could no longer keep. That is what the answer below is for.
///
/// **The log alone.** Where the controls are is not something the log was
/// holding, and a press that wiped both was one gesture answering two
/// questions; see [`ClearControllerStateRequest`].
#[derive(Debug, Encode, Decode)]
pub struct ClearMidiMonitorRequest;

/// Where the desk's numbering stands now that it is keeping nothing.
///
/// **Answered rather than assumed**, so the window can start asking from here
/// instead of from `0`. Asking from `0` again would be asking for everything
/// kept — which is nothing, correctly — but it would also make
/// [`MidiMonitorResponse::missed`] the whole run, and the window would announce
/// that it had missed every message the user had just deliberately discarded.
///
/// **That is the second instance of one mistake, and the pair is worth
/// knowing.** The first is on the desk's side: `missed` was once derived from
/// the ring's length, which reported a deliberately dropped device's messages
/// as ones the desk could no longer keep (`livemix`'s `Monitor::oldest`). Both
/// come from the same slip — reading *gone* as *lost* — and in a subsystem
/// whose whole claim is that it can be believed, a window crying missed over
/// something the user chose is the one failure it cannot afford.
#[derive(Debug, Default, Encode, Decode)]
pub struct ClearMidiMonitorResponse {
    /// The sequence the next message will take.
    pub next: u64,
}

/// What has been sent, and what is being sent.
///
/// Both halves in one answer rather than two requests, because they are one
/// fold of one stream: a window that asked separately could draw a knob at a
/// value the log beside it has not reached.
#[derive(Debug, Default, Encode, Decode)]
pub struct MidiMonitorResponse {
    /// Every kept message after the sequence asked for, oldest first.
    pub events: Vec<MidiEvent>,
    /// Every source that has said anything this run, whether or not it said any
    /// of it recently — a controller that has gone quiet is exactly what somebody
    /// opens this window to find out about.
    pub sources: Vec<MidiSource>,
    /// How many messages after that sequence the server no longer keeps; see
    /// [`LogsResponse::missed`].
    pub missed: u64,
    /// The sequence this run has reached, which is also what tells a restarted
    /// server from a quiet one; see [`LogsResponse::next`].
    pub next: u64,
    /// The desk's clock at the moment this was answered, against which every
    /// `at` is read.
    ///
    /// **Without it "moving" never stops being true.** A window taking the
    /// newest `at` it can see as the present has a clock that only advances when
    /// a message arrives — so a knob swept once and let go stays marked as
    /// moving for as long as nothing else moves, which is precisely the case
    /// somebody is watching for.
    ///
    /// The *server's* clock and not the browser's, for the reason the stamps
    /// are the server's: the two are as often as not different machines, and a
    /// page whose own clock ran a minute ahead would draw every control as idle
    /// however hard the controller was being worked.
    pub now: u64,
}

/// Where this server is listening, and what it could listen on instead.
///
/// Where one link to another livemix stands.
///
/// **One word for it, and one set of words everywhere it is drawn.** The failure
/// this exists to prevent is exactly the drift: a routing matrix that goes on
/// drawing a peer's cells as though they were live while the settings page has
/// known for a minute that the link is down is a mixer lying about where the
/// signal is going.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[musli(Text, tag = "type", name_all = "kebab-case")]
pub enum PeerState {
    /// Trying, and it may yet work. Where a link starts, and where it goes back
    /// to whenever one that was up drops.
    #[default]
    Connecting,
    /// Up, and speaking a version both ends agreed on.
    Connected,
    /// Not reachable. **Comes back on its own**: the network is out, or the far
    /// end is not running yet, and neither wants anybody's attention.
    Down,
    /// Turned away, and it will not come right by waiting.
    ///
    /// Separate from [`PeerState::Down`] deliberately. A version mismatch or a
    /// bad key never resolves itself, and a single "not connected" makes it look
    /// like a network that is merely out for as long as somebody is willing to
    /// wait for it.
    Refused,
}

impl PeerState {
    /// A short, stable word for it — what a browser test reaches for, and what a
    /// stylesheet colours by. Not what a person reads: that is localised.
    pub fn short(self) -> &'static str {
        match self {
            PeerState::Connecting => "connecting",
            PeerState::Connected => "connected",
            PeerState::Down => "down",
            PeerState::Refused => "refused",
        }
    }
}

/// Where every configured link stands.
///
/// One event carrying all of them rather than one per peer, because they are
/// drawn as a set: a page listing four links reads them together, and four
/// messages to say one of them moved is four renders of the same list.
#[derive(Debug, Default, Clone, PartialEq, Eq, Encode, Decode)]
pub struct PeersEvent {
    pub peers: Vec<PeerLink>,
}

/// Where one configured link stands, and how it is carrying.
///
/// Two questions rather than one, because they fail differently: a link that is
/// *down* is not carrying at all, and one that is up but not on the fast path is
/// carrying perfectly well over the socket the browser uses. Folding the second
/// into [`PeerState`] would make an optimisation look like a fault.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub struct PeerLink {
    pub id: PeerId,
    pub state: PeerState,
    /// Whether signal is going over datagrams rather than over the control
    /// socket.
    ///
    /// **Said, because the failure it reports is silent.** A link that asked for
    /// the fast path and found nothing arriving goes back to the ordinary one
    /// and carries on working — which is the right thing to do and exactly the
    /// sort of thing somebody would otherwise spend an evening not noticing.
    pub fast: bool,
    /// What this link has lost since it came up.
    ///
    /// Said for the same reason [`PeerLink::fast`] is, and more so: a link
    /// dropping signal *works*. It carries most of what it is given, and the
    /// part it does not arrives as a note that never sounded or a fader that
    /// jumped — which reads as a desk behaving strangely rather than as a
    /// network losing packets, and is the difference between an evening spent
    /// on the wire and one spent on the mix.
    pub faults: PeerFaults,
}

/// What one link has failed to carry, counted since the conversation began.
///
/// **Since the conversation, not since the process.** A link that drops and
/// comes back is a new conversation and starts from nothing: carrying a count
/// across a reconnection would report a fault that a person has already fixed.
///
/// Three numbers rather than one, because they are three different faults with
/// three different answers — the wire, the ordering, and this machine.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub struct PeerFaults {
    /// Runs that never arrived.
    ///
    /// The network lost them. On the control socket this cannot happen at all,
    /// so anything here at all is worth reading.
    pub lost: u64,
    /// Runs that arrived after a later one had already been played.
    ///
    /// Told apart from [`PeerFaults::lost`] because the answer is different:
    /// signal that is merely late is what a jitter buffer is *for*, and a link
    /// showing this and nothing else is one asking for a depth rather than one
    /// on a failing wire. See `network::jitter`.
    pub late: u64,
    /// Signal that arrived and was not played.
    ///
    /// Not the network's fault and not the far end's: it crossed. Either the
    /// handover to the audio thread filled up, or a feed threw blocks away to
    /// catch up with a backlog — which are the same fault told from the two
    /// sides of that handover, and both mean this desk did not keep up with
    /// what it was sent.
    ///
    /// Counted apart from the other two so that a fault here is not an evening
    /// spent looking at a wire that was carrying perfectly.
    pub dropped: u64,
}

impl PeerFaults {
    /// Whether there is anything here to say.
    ///
    /// What decides whether a link is drawn with a badge at all: every link
    /// carries a count, and one on all of them would say nothing.
    #[inline]
    pub fn any(&self) -> bool {
        self.lost > 0 || self.late > 0 || self.dropped > 0
    }

    /// Everything that did not arrive or was not taken, as one number.
    ///
    /// For the badge, which has room for a number and not for three. The
    /// breakdown is what the hint is for.
    #[inline]
    pub fn total(&self) -> u64 {
        self.lost
            .saturating_add(self.late)
            .saturating_add(self.dropped)
    }
}

/// Reported rather than derived from the stored setting, and reported in three
/// parts, because those are three different questions: what is *in force*, what
/// this process was *launched* with, and what this machine can be reached *at*.
/// A client that only knew the stored row could not tell a setting that has been
/// applied from one that is waiting for a restart.
#[derive(Debug, Default, Clone, PartialEq, Eq, Encode, Decode)]
pub struct ServerEvent {
    /// The address actually bound, as the operating system resolved it. This is
    /// where the port chosen by [`Bind::RANDOM`] can finally be read.
    pub bound: String,
    /// The bind configuration this process started from: the stored setting if
    /// there was one, and otherwise nothing, meaning `--bind` stood.
    ///
    /// **What this process was launched with, which is no longer the same as
    /// what is in force.** The address moves while livemix runs now, so this is
    /// only history — useful for saying what a restart would go back to, and the
    /// wrong thing to compare a stored setting against. See
    /// [`ServerEvent::binding`].
    pub launched: Option<Bind>,
    /// The bind configuration actually in force, or `None` where nothing is
    /// stored and `--bind` still stands.
    ///
    /// **What a stored setting is compared against to answer "is this in force
    /// yet".** Comparing against [`ServerEvent::launched`] would report every
    /// address as pending once one had been moved to, since that is fixed at
    /// startup; comparing against [`ServerEvent::bound`] would compare a host
    /// name with the address it resolved to and report `localhost` as pending
    /// forever. This is the setting itself, said back once it has been honoured.
    ///
    /// It lags the stored row exactly when the move did not work: an address
    /// that could not be bound leaves this at the one still being served, which
    /// is how a page knows to say the change did not take.
    #[musli(default)]
    pub binding: Option<Bind>,
    /// Every address this machine has, so that choosing one is picking from a
    /// list rather than knowing what to type.
    pub addresses: Vec<ServerAddress>,
    /// Whether this machine is running as a satellite, as it actually started.
    ///
    /// In force rather than stored, for the reason [`ServerEvent::launched`] is:
    /// a client that only knew the row could not tell a setting that has been
    /// applied from one that is waiting for a restart.
    pub satellite: bool,
    /// Where this server writes its log, or `None` where it has nowhere to.
    ///
    /// Reported rather than known, for the reason [`TransportEvent::directory`]
    /// is: the path is whatever the platform hands this user, and the browser
    /// may not even be on the same machine. Shown so it can be read and typed
    /// somewhere else; [`OpenLogsRequest`] is what opens it where it is.
    pub logs: Option<String>,
    /// The port datagrams are actually being taken on, or `None` for a machine
    /// taking none.
    ///
    /// **In force rather than stored, which is the whole reason it is here** and
    /// not read off `PeerConfig` like the rest of that setting. The two agree
    /// almost always and disagree in exactly the case worth saying out loud: a
    /// port already spoken for, or an address this machine does not have, leaves
    /// the row saying one thing and this saying `None`.
    ///
    /// That case used to be impossible to reach without a restart, so nothing
    /// needed to report it. Now that the socket is opened when the setting is,
    /// a machine can sit with UDP switched on and nothing listening, and without
    /// this it would look exactly like one that is working. See
    /// `livemix::network::taking`.
    #[musli(default)]
    pub datagrams: Option<u16>,
}

/// One address this machine can be reached at.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct ServerAddress {
    /// The interface it belongs to, as the system names it: `lo`, `wlan0`.
    pub name: String,
    /// The address itself, in the form [`Bind::host`] takes: no brackets around
    /// an IPv6 literal, since those belong to the text form and not to the
    /// address.
    pub address: String,
    /// Whether binding here keeps livemix off the network. Answered by the
    /// server, off the address itself, so that it is decided the same way
    /// [`Bind::is_local`] decides it.
    pub loopback: bool,
}

/// Install or remove livemix's autostart entry.
///
/// Deliberately not a configuration value, for the same reason a forced quantum
/// is not: what autostart looks like belongs to the desktop rather than to
/// livemix, and anything else may change it. Storing a copy would only give the
/// two something to disagree about, so it is asked for here and reported back in
/// [`AutostartEvent`] once the platform has been made to match.
#[derive(Debug, Encode, Decode)]
pub struct SetAutostartRequest {
    /// Whether livemix should start with the desktop session.
    pub enabled: bool,
}

/// Whether livemix starts with the desktop session, as the platform currently
/// has it.
///
/// Re-read rather than remembered, so a user who unticks livemix in their
/// desktop's own startup settings sees it turn off here too.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Encode, Decode)]
pub struct AutostartEvent {
    /// Whether this server can change it at all: false on a platform with no
    /// mechanism, and on a server which was not told how to relaunch itself.
    /// The toggle is worth hiding rather than disabling when this is false.
    pub supported: bool,
    /// Whether livemix is currently set to start with the session.
    pub enabled: bool,
}

/// How livemix's audio thread came by the priority it is running at.
///
/// Reported rather than stored, for the same reason [`AutostartEvent`] is: what a
/// thread is actually scheduled as depends on how the machine was set up, so it is
/// something to read back rather than something a browser can know from what it
/// asked for.
///
/// The two grants are told apart because they are different facts about the
/// machine (one says the kernel was willing, the other says it was not and
/// something else vouched for us), and that is the first thing worth knowing
/// when a cycle is late on one desk and not another.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[musli(Text, tag = "type")]
pub enum Realtime {
    /// Ordinary scheduling, because nothing asked for anything else.
    #[default]
    #[musli(Text, name = "normal")]
    Normal,
    /// The kernel granted it outright, which is what a machine with `rtprio` in
    /// its limits does.
    #[musli(Text, name = "direct")]
    Direct,
    /// rtkit granted it on livemix's behalf, which is the route left when the
    /// kernel refuses.
    #[musli(Text, name = "rtkit")]
    Rtkit,
    /// It was asked for and nothing would grant it, so the audio thread is
    /// running at ordinary priority after all.
    ///
    /// Deliberately not [`Normal`][Self::Normal]: the two sound identical and are
    /// opposite answers to whether this is how it was meant to be, which is the
    /// whole of what a client draws here.
    #[musli(Text, name = "denied")]
    Denied,
    /// MMCSS took the audio thread into its `Pro Audio` task at the critical
    /// band, which is the Windows answer and is not a priority number.
    ///
    /// **Its own reading because it is a different promise.** The two grants
    /// above say the kernel put the thread at the front of a queue; this says the
    /// scheduler has undertaken to *serve* that queue — a guaranteed share of
    /// each period rather than a place in line for it. Which of the two livemix
    /// has is the first thing worth knowing when a cycle is late.
    #[musli(Text, name = "pro-audio")]
    ProAudio,
}

/// What the graph clock is doing, and what the daemon's settings say it may do.
///
/// Every field is optional because every one of them is something we were told
/// rather than something we know: livemix has run no cycle before its first
/// one, and the daemon's settings are unknown until its `settings` object has
/// been bound.
///
/// Livemix's own audio thread is reported here too. It is not the daemon's
/// business, but it is read in exactly the same breath (the buffer size and
/// whether the thread can hold it are one question asked twice), and it moves
/// as rarely, which is what makes this the message to carry it.
#[derive(Debug, Default, Clone, PartialEq, Eq, Encode, Decode)]
pub struct GraphClockEvent {
    /// Frames per cycle the graph is actually running, as of the last cycle.
    pub quantum: Option<u32>,
    /// The rate the graph is actually running at, in Hz.
    pub rate: Option<u32>,
    /// The sample format livemix's own ports negotiated, e.g. `F32P`.
    pub format: Option<String>,
    /// `clock.quantum`, what drivers settle on when nothing constrains them.
    pub default_quantum: Option<u32>,
    /// `clock.rate`, the rate they settle on likewise.
    pub default_rate: Option<u32>,
    /// `clock.force-quantum`, with PipeWire's zero-means-nothing collapsed into
    /// `None`: the quantum the whole graph is currently pinned to, if any.
    pub forced_quantum: Option<u32>,
    /// `clock.force-rate`, collapsed the same way.
    pub forced_rate: Option<u32>,
    /// `clock.min-quantum`, the floor a negotiated quantum is held to.
    pub min_quantum: Option<u32>,
    /// `clock.max-quantum`, the ceiling it is held to.
    pub max_quantum: Option<u32>,
    /// `clock.quantum-limit`, the largest quantum the daemon will run at all.
    ///
    /// **Every reading above this one is a graph's**, which is to say a daemon's
    /// answer about a size the whole machine shares. A backend that opens its own
    /// devices leaves them unset and answers per endpoint instead, on that
    /// endpoint's own node — see [`graph::period`], and [`GraphNode::periods`],
    /// which is the shape a picker reads them in. It used to fill them from
    /// whichever endpoint the cycle happened to be paced by, so a client was told
    /// one device's range and default as though they were the machine's.
    pub quantum_limit: Option<u32>,
    /// Whether the daemon's settings can be written: false until its `settings`
    /// object has been bound, and while it cannot be, nothing can be enforced.
    pub writable: bool,
    /// Whether this platform has any way to raise the audio thread's priority.
    /// False is worth *hiding* the switch rather than disabling it, exactly as
    /// [`AutostartEvent::supported`] is.
    pub realtime_supported: bool,
    /// Whether livemix is currently asking for realtime, which is the stored
    /// setting resolved against how the server was launched.
    ///
    /// This is what a switch draws from, not [`GraphConfig::realtime`]: the stored
    /// value has a third state meaning "whatever the process was started as", and
    /// resolving it is the server's job rather than something every client has to
    /// be told the launch arguments in order to do.
    pub realtime_wanted: bool,
    /// How the audio thread`s priority was actually come by, which is not the
    /// same question as what was asked for. A mixer on a machine with no realtime
    /// to give reports [`Realtime::Denied`] while still wanting it.
    pub realtime: Realtime,
    /// Every audio backend livemix knows, and what this machine can do with each.
    ///
    /// **All of them, including the ones this build has no code for.** A list
    /// that hid those would mean something different on every machine, and a
    /// settings page could not tell "not in this build" from "not offered".
    pub backends: Vec<AudioBackendStatus>,
    /// Which backend livemix means to run: the stored setting resolved against
    /// how the server was launched.
    ///
    /// What a chooser draws from, for the same reason [`GraphClockEvent::realtime_wanted`]
    /// is: the stored value has a third state meaning "whatever the process was
    /// started as", and resolving it is the server`s job.
    pub backend_wanted: Option<AudioBackendKind>,
    /// Which backend is actually running, or `None` when none is.
    ///
    /// **Wanted and running disagreeing is the error state worth drawing.** It
    /// means the setting names something that will not start — a daemon that is
    /// down, or a backend this build does not have — and the setting is kept
    /// rather than corrected, so the page has to say so.
    pub backend: Option<AudioBackendKind>,
}

/// A plugin has been added, moved, or otherwise changed structurally.
///
/// Carries the whole instance rather than a delta: an instance is small, and a
/// client that has just connected needs the same message as one that has been
/// watching all along.
#[derive(Debug, Encode, Decode)]
#[musli(global)]
pub struct PluginUpdatedEvent {
    /// The chain host the plugin belongs to.
    pub host: ChainHost,
    /// The plugin identifier.
    pub id: PluginId,
    /// Which builtin plugin this is.
    pub kind: PluginKind,
    /// Which of the host's two chains it sits in.
    pub insertion: Insertion,
    /// Its position within that chain.
    pub order: u32,
    /// Whether it processes, as opposed to being bypassed in place.
    pub enabled: bool,
    /// Every setting it has stored, keyed by parameter key. A parameter that
    /// has never been touched is absent, and the client falls back to the
    /// descriptor's default.
    pub settings: Vec<(String, Value)>,
    /// Where its detector reads, if it has been keyed off another strip.
    /// [`Sidechain::NONE`] is the ordinary case: it detects off its own input.
    pub sidechain: Sidechain,
    /// Which of its outputs carries on down the chain. `0`, the main output, is
    /// the ordinary case.
    pub output: u8,
    /// Whether the chain carries on with what it produced at all. See
    /// [`SetPluginInChainRequest`].
    ///
    /// **Defaulted, and defaulted to `true`**: a plugin is in the chain it is
    /// in, so an event from a build that did not carry this says exactly what an
    /// ordinary one says.
    #[musli(default = in_chain, skip_encoding_if = is_in_chain)]
    pub in_chain: bool,
    /// Every output of it that is delivered somewhere, in no particular order.
    /// Usually empty.
    pub taps: Vec<PluginTap>,
}

/// What [`PluginUpdatedEvent::in_chain`] is when nobody has said otherwise.
fn in_chain() -> bool {
    true
}

fn is_in_chain(in_chain: &bool) -> bool {
    *in_chain
}

/// A plugin has been removed.
#[derive(Debug, Encode, Decode)]
pub struct PluginRemovedEvent {
    /// The chain host the plugin belonged to.
    pub host: ChainHost,
    /// The plugin identifier.
    pub id: PluginId,
}

/// An application-level JSON configuration value was loaded or changed.
#[derive(Debug, Encode, Decode)]
#[musli(global)]
pub struct ConfigUpdatedEvent {
    /// Which setting this is. See [`SetConfigRequest::key`].
    pub key: ConfigKey,
    /// What is stored against it; see [`SetConfigRequest::value`].
    pub value: Value,
    /// Which set of settings this belongs to. A session value is only ever sent
    /// to clients that have joined the session it came from, so it names no
    /// session of its own.
    pub scope: ConfigScope,
}

/// An application-level configuration value is gone.
///
/// The counterpart of [`ConfigUpdatedEvent`], and it has to be one: a client
/// holds these decoded, so a value that is simply never mentioned again would go
/// on being the last thing it was told.
#[derive(Debug, Encode, Decode)]
pub struct ConfigRemovedEvent {
    pub key: ConfigKey,
    pub scope: ConfigScope,
}

/// A session exists, or has been created.
///
/// Carries nothing but the identifier: a session has no columns, only the
/// configuration values that follow it, exactly as a port's name and colours
/// follow the port.
#[derive(Debug, Encode, Decode)]
pub struct SessionUpdatedEvent {
    pub session_id: SessionId,
}

/// One of a session's configuration values, as the server now holds it.
#[derive(Debug, Encode, Decode)]
#[musli(global)]
pub struct SessionConfigUpdatedEvent {
    pub session_id: SessionId,
    pub key: ConfigKey,
    pub value: Value,
}

/// A session has been removed. Any client that was in it has been moved to
/// [`SessionId::DEFAULT`] and told so with its own [`SessionJoinedEvent`].
#[derive(Debug, Encode, Decode)]
pub struct SessionRemovedEvent {
    pub session_id: SessionId,
}

/// The receiving client is now in this session.
///
/// Everything the session was showing follows as [`ConfigUpdatedEvent`]s at
/// [`ConfigScope::Session`], so a client discards the session settings it holds
/// when this arrives rather than trying to work out which of them still apply.
#[derive(Debug, Encode, Decode)]
pub struct SessionJoinedEvent {
    pub session_id: SessionId,
}

/// How many clients are in each session.
///
/// One entry per session that has anyone in it; a session nobody has joined is
/// simply absent rather than present with a zero.
#[derive(Debug, Encode, Decode)]
pub struct SessionsPresenceEvent {
    pub counts: Vec<(SessionId, u32)>,
}

/// What a dynamics plugin is doing to the signal right now, for the transfer
/// curve's operating point.
#[derive(Debug, Default, Clone, Copy, Encode, Decode)]
pub struct PluginLevels {
    /// The peak of the audio entering the plugin, in dBFS.
    ///
    /// The audio on its way past, never the detector. The two are the same
    /// signal until a sidechain is routed, and a meter that quietly showed the
    /// key instead would be wrong exactly when the routing is worth looking at.
    pub input: f32,
    /// The peak of the audio leaving it, in dBFS.
    pub output: f32,
    /// The level the detector reached, in dBFS: the key when one is routed, and
    /// the plugin's own input when it is not.
    ///
    /// Where the plugin is sitting along its transfer curve, so it is what the
    /// operating point is plotted at: the curve is a function of this and of
    /// nothing else.
    pub detector: f32,
    /// How much gain the plugin is applying, in decibels. Negative for a
    /// compressor reducing, negative for an expander attenuating, zero at rest.
    pub reduction: f32,
}

/// Add a persistent link between a livemix port and an external PipeWire port.
#[derive(Debug, Encode, Decode)]
pub struct AddGraphLinkRequest {
    /// The livemix port to link.
    pub port: PortId,
    /// Which channel of that port to link; `0` for a mono port.
    pub channel: u32,
    /// What to connect it to, as a rule over the properties of a graph port and
    /// the node that owns it.
    pub rule: Rule,
}

/// Change what an existing graph link is looking for.
///
/// Its own request rather than a field of an update that also carries the
/// enabled flag: a rule is typed, and a request that carried both would let a
/// keystroke in flight put back a switch somebody else had just moved.
#[derive(Debug, Encode, Decode)]
pub struct SetGraphLinkRuleRequest {
    /// The graph link to re-aim.
    pub id: GraphLinkId,
    /// What it should now be looking for.
    pub rule: Rule,
}

/// Remove a persistent graph link.
#[derive(Debug, Encode, Decode)]
pub struct RemoveGraphLinkRequest {
    /// The graph link to remove.
    pub id: GraphLinkId,
}

/// Take down every link this rule made and ask for them again.
///
/// **Nothing about the rule changes**, which is what makes it a separate
/// request rather than a restatement of the rule: what is being said is that
/// what livemix believes it wired is not what is wired, and the way to settle
/// that is to forget the belief. The daemon can refuse a link — a node
/// suspended mid-reconfigure, ports that have not settled — and until it says
/// so there is no way to tell a link that was refused from one on its way, so
/// there has to be a way to ask again by hand. Deleting the rule and writing it
/// out again is what that took.
#[derive(Debug, Encode, Decode)]
pub struct ReapplyGraphLinkRequest {
    /// The graph link to wire again.
    pub id: GraphLinkId,
}

/// Enable or disable a persistent graph link.
#[derive(Debug, Encode, Decode)]
pub struct SetGraphLinkEnabledRequest {
    /// The graph link to update.
    pub id: GraphLinkId,
    /// Whether the link should be active.
    pub enabled: bool,
}

/// A graph link has been added or updated.
#[derive(Debug, Encode, Decode)]
pub struct GraphLinkUpdatedEvent {
    /// The graph link identifier.
    pub id: GraphLinkId,
    /// The livemix port this link is attached to.
    pub port: PortId,
    /// Which channel of that port the link is attached to; `0` for a mono port.
    pub channel: u32,
    /// The direction of the livemix port.
    pub direction: Direction,
    /// What this link is looking for.
    pub rule: Rule,
    /// Whether the link is active.
    pub enabled: bool,
}

/// A graph link has been removed.
#[derive(Debug, Encode, Decode)]
pub struct GraphLinkRemovedEvent {
    /// The graph link identifier.
    pub id: GraphLinkId,
}

/// A link somebody else made, joining one channel of a livemix port to a port
/// out in the graph.
///
/// **Three words for three things, and they are not the same thing.** A *graph
/// link* is a rule livemix keeps ([`GraphLinkConfig`]); a link livemix made for
/// one is its own and is not reported here; and a *foreign link* is a real
/// PipeWire link on the same pairing that somebody else asked for — a patchbay,
/// `pw-link`, a session manager putting a device back. It is reported so the
/// patchbay can draw it, since a tick that only showed livemix's own links would
/// say a port was unwired while audio was running through it.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub struct ForeignLink {
    /// The link's own global id, which is what taking it down names.
    pub id: GlobalId,
    /// The livemix port this end of it lands on, and which channel of it.
    pub port: PortId,
    pub channel: u32,
    /// The graph port at the other end, by the id the patchbay's rows are keyed
    /// on.
    pub peer: GlobalId,
}

/// Every foreign link livemix can currently see, as one set.
///
/// Sent whole rather than diffed, because what is worth knowing is the shape of
/// the set — a cell asks "is this pairing wired by somebody else", which is a
/// question about all of them — and because the daemon reports a link going
/// away and a link arriving as two events with nothing joining them.
#[derive(Debug, Encode, Decode)]
pub struct ForeignLinksEvent {
    /// Every foreign link, in a stable order.
    pub links: Vec<ForeignLink>,
}

/// One device another machine is sharing, as this one currently sees it.
///
/// **Live, not stored.** It is what the far end said while the link was up, and
/// it goes when the link does — what survives is the [`Subscription`] over here
/// and the flag over there. A subscribed device that is not currently shared is
/// the same greyed row a named-but-absent local device is, for the same reason,
/// and it is drawn from the subscription rather than from this.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub struct SharedDevice {
    /// Which machine is sharing it, and that machine's own name for it — the
    /// controller over there. The pair, because that number is the sharing
    /// machine's own and two machines number theirs separately.
    pub machine: MachineId,
    pub controller: ControllerId,
    /// What that machine calls it, which is what this one draws.
    pub name: String,
    /// Whether it has anything to be told, and so whether driving it is
    /// something to offer at all.
    pub feedback: bool,
    /// Which machine currently drives it, if any — possibly this one.
    ///
    /// Said by the sharing end so that every subscriber draws the same answer
    /// rather than each believing it won the claim.
    pub driven_by: Option<MachineId>,
}

/// Every device every joined machine is currently sharing, as one set.
///
/// Sent whole rather than diffed, for the reason [`ForeignLinksEvent`] is: what
/// is worth knowing is the shape of the set, and it is restated whole on the
/// wire it arrived on anyway.
#[derive(Debug, Encode, Decode)]
pub struct SharedDevicesEvent {
    pub devices: Vec<SharedDevice>,
}

/// An object has left the PipeWire graph.
///
/// One shape for nodes and for ports, since the variant that carries it says
/// which of the two left and there is nothing else to say about a thing that is
/// no longer there.
#[derive(Debug, Encode, Decode)]
pub struct GraphObjectRemovedEvent {
    /// The id the object had.
    pub id: GlobalId,
}

/// Message sent when initialy connecting to the server, sending over the state
/// to the client.
/// `#[musli(global)]` because several of the events it carries hold a
/// [`Value`], and an allocator pinned in a variant is pinned in the enum
/// that holds it.
#[derive(Debug, Encode, Decode)]
#[musli(global)]
pub enum StateEvent {
    /// The client is connected.
    Connected,
    /// A client is fully configured.
    Started,
    /// A streamed port state update.
    PortUpdated(PortUpdatedEvent),
    /// One of a port's configuration values changed. Always follows the
    /// `PortUpdated` that introduced the port, so a value never arrives for a
    /// port the receiver has not been told about.
    #[musli(Text, name = "port-config-updated")]
    PortConfigUpdated(PortConfigUpdatedEvent),
    /// A port has been removed.
    PortRemoved(PortRemovedEvent),
    /// A bus has been updated.
    BusUpdated(BusUpdatedEvent),
    /// One of a bus's configuration values changed. Always follows the
    /// `BusUpdated` that introduced the bus.
    #[musli(Text, name = "bus-config-updated")]
    BusConfigUpdated(BusConfigUpdatedEvent),
    /// A bus has been removed.
    BusRemoved(BusRemovedEvent),
    /// A source feeding a bus has been updated.
    BusInputUpdated(BusInputUpdatedEvent),
    /// A destination the bus mix is delivered to has been updated.
    BusOutputUpdated(BusOutputUpdatedEvent),
    /// A direct out — an input delivered straight to an output, with no bus in
    /// between — has been updated.
    #[musli(Text, name = "port-output-updated")]
    PortOutputUpdated(PortOutputUpdatedEvent),
    /// A DCA has been added or changed.
    #[musli(Text, name = "dca-updated")]
    DcaUpdated(DcaUpdatedEvent),
    /// One of a DCA's configuration values changed. Always follows the
    /// `DcaUpdated` that introduced the DCA.
    #[musli(Text, name = "dca-config-updated")]
    DcaConfigUpdated(DcaConfigUpdatedEvent),
    /// A DCA has been removed.
    #[musli(Text, name = "dca-removed")]
    DcaRemoved(DcaRemovedEvent),
    /// A strip has been put under a DCA, or taken back out.
    #[musli(Text, name = "dca-assigned")]
    DcaAssigned(DcaAssignedEvent),
    /// Update ports order.
    PortsOrdered(PortsOrderedEvent),
    /// Update buses order.
    BusesOrdered(BusesOrderedEvent),
    /// Update DCAs order.
    #[musli(Text, name = "dcas-ordered")]
    DcasOrdered(DcasOrderedEvent),
    /// Received DSP timings.
    TimingsUpdated(TimingsEvent),
    /// Every window the server is still keeping, handed over whole. Sent when a
    /// client connects; after that each `TimingsWindows` is what to append.
    #[musli(Text, name = "timings-history")]
    TimingsHistory(TimingsHistoryEvent),
    /// The windows published since the last of these, to be appended to the
    /// history above.
    #[musli(Text, name = "timings-windows")]
    TimingsWindows(TimingsWindowsEvent),
    /// What each device livemix has open is doing, on a backend that opens its
    /// own. Sent only when it changes, which on a desk that is not glitching is
    /// never.
    #[musli(Text, name = "devices-health")]
    DevicesHealthUpdated(DevicesHealthEvent),
    /// A graph link has been added or updated.
    GraphLinkUpdated(GraphLinkUpdatedEvent),
    /// A graph link has been removed.
    GraphLinkRemoved(GraphLinkRemovedEvent),
    /// A node appeared in the PipeWire graph, or the properties it announced
    /// have changed. Always precedes the ports that belong to it.
    #[musli(Text, name = "graph-node-updated")]
    GraphNodeUpdated(GraphNode),
    /// A node left the PipeWire graph, after every port of it has.
    #[musli(Text, name = "graph-node-removed")]
    GraphNodeRemoved(GraphObjectRemovedEvent),
    /// A port appeared in the PipeWire graph, or the properties it announced
    /// have changed. Never arrives before the node that owns it.
    #[musli(Text, name = "graph-port-updated")]
    GraphPortUpdated(GraphPort),
    /// A port left the PipeWire graph.
    #[musli(Text, name = "graph-port-removed")]
    GraphPortRemoved(GraphObjectRemovedEvent),
    /// The set of links somebody else made onto livemix's ports has changed.
    #[musli(Text, name = "foreign-links-updated")]
    ForeignLinksUpdated(ForeignLinksEvent),
    /// What every joined machine is currently sharing, restated whole.
    SharedDevicesUpdated(SharedDevicesEvent),
    /// A plugin has been added or changed.
    PluginUpdated(PluginUpdatedEvent),
    /// A plugin has been removed.
    PluginRemoved(PluginRemovedEvent),
    /// An application-level configuration value was loaded or changed.
    ConfigUpdated(ConfigUpdatedEvent),
    /// An application-level configuration value is gone.
    #[musli(Text, name = "config-removed")]
    ConfigRemoved(ConfigRemovedEvent),
    /// A session exists, or has been created.
    #[musli(Text, name = "session-updated")]
    SessionUpdated(SessionUpdatedEvent),
    /// One of a session's configuration values changed. Always follows the
    /// `SessionUpdated` that introduced the session.
    #[musli(Text, name = "session-config-updated")]
    SessionConfigUpdated(SessionConfigUpdatedEvent),
    /// A session has been removed.
    #[musli(Text, name = "session-removed")]
    SessionRemoved(SessionRemovedEvent),
    /// The receiving client has joined a session.
    #[musli(Text, name = "session-joined")]
    SessionJoined(SessionJoinedEvent),
    /// Everything the joined session holds has now been stated.
    ///
    /// The other half of [`StateEvent::SessionJoined`], and the reason both
    /// exist: what a session is showing is one row per window and one per
    /// setting, and a client that redrew on each of them would draw the
    /// arrangement being assembled a window at a time. Between the two it
    /// applies without waking anything, and this is what puts the controller up.
    ///
    /// It closes a *join*, where [`StateEvent::Started`] closes a connect: the
    /// machine's own state is stated up front, but the session's cannot be until
    /// the client has said which session it is in, so a controller is only ready
    /// once both have arrived.
    #[musli(Text, name = "session-stated")]
    SessionStated,
    /// How many clients each session is holding.
    #[musli(Text, name = "sessions-presence")]
    SessionsPresence(SessionsPresenceEvent),
    /// What livemix is waiting to learn a MIDI mapping onto, if anything.
    #[musli(Text, name = "midi-learn")]
    MidiLearn(MidiLearnEvent),
    /// Where every link to another livemix stands.
    #[musli(Text, name = "peers")]
    Peers(PeersEvent),
    /// What the graph clock is doing, and what the daemon will let it do.
    #[musli(Text, name = "graph-clock-updated")]
    GraphClockUpdated(GraphClockEvent),
    /// Whether livemix starts with the desktop session.
    #[musli(Text, name = "autostart-updated")]
    AutostartUpdated(AutostartEvent),
    /// Where this server is listening, and where else it could.
    #[musli(Text, name = "server-updated")]
    ServerUpdated(ServerEvent),
    /// A recording track has been added or changed.
    #[musli(Text, name = "track-updated")]
    TrackUpdated(TrackUpdatedEvent),
    /// One of a track's configuration values changed. Always follows the
    /// `TrackUpdated` that introduced the track.
    #[musli(Text, name = "track-config-updated")]
    TrackConfigUpdated(TrackConfigUpdatedEvent),
    /// A track has been removed, and every take on it with it.
    #[musli(Text, name = "track-removed")]
    TrackRemoved(TrackRemovedEvent),
    /// Update tracks order.
    #[musli(Text, name = "tracks-ordered")]
    TracksOrdered(TracksOrderedEvent),
    /// A take has been recorded, moved or cut. Never arrives before the
    /// `TrackUpdated` for the track it sits on.
    #[musli(Text, name = "snippet-updated")]
    SnippetUpdated(SnippetUpdatedEvent),
    /// A take is gone.
    #[musli(Text, name = "snippet-removed")]
    SnippetRemoved(SnippetRemovedEvent),
    RecordingUpdated(RecordingUpdatedEvent),
    RecordingRemoved(RecordingRemovedEvent),
    /// What the playhead is doing.
    ///
    /// Only what it is *doing*: where it has got to rides the meter frame
    /// instead, at sixty a second, because a playhead is something drawn against
    /// rather than state to be agreed on. See [`SamplesBody::transport`].
    #[musli(Text, name = "transport-updated")]
    TransportUpdated(TransportEvent),
}

impl StateEvent {
    pub fn kind(&self) -> &'static str {
        match self {
            StateEvent::Connected => "connected",
            StateEvent::Started => "started",
            StateEvent::PortUpdated(_) => "port-updated",
            StateEvent::PortConfigUpdated(_) => "port-config-updated",
            StateEvent::PortRemoved(_) => "port-removed",
            StateEvent::BusUpdated(_) => "bus-updated",
            StateEvent::BusConfigUpdated(_) => "bus-config-updated",
            StateEvent::BusRemoved(_) => "bus-removed",
            StateEvent::BusInputUpdated(_) => "bus-input-updated",
            StateEvent::BusOutputUpdated(_) => "bus-output-updated",
            StateEvent::PortOutputUpdated(_) => "port-output-updated",
            StateEvent::DcaUpdated(_) => "dca-updated",
            StateEvent::DcaConfigUpdated(_) => "dca-config-updated",
            StateEvent::DcaRemoved(_) => "dca-removed",
            StateEvent::DcaAssigned(_) => "dca-assigned",
            StateEvent::PortsOrdered(_) => "ports-ordered",
            StateEvent::BusesOrdered(_) => "buses-ordered",
            StateEvent::DcasOrdered(_) => "dcas-ordered",
            StateEvent::TimingsUpdated(_) => "timings-updated",
            StateEvent::TimingsHistory(_) => "timings-history",
            StateEvent::TimingsWindows(_) => "timings-windows",
            StateEvent::DevicesHealthUpdated(_) => "devices-health",
            StateEvent::GraphLinkUpdated(_) => "graph-link-updated",
            StateEvent::GraphLinkRemoved(_) => "graph-link-removed",
            StateEvent::GraphNodeUpdated(_) => "graph-node-updated",
            StateEvent::GraphNodeRemoved(_) => "graph-node-removed",
            StateEvent::GraphPortUpdated(_) => "graph-port-updated",
            StateEvent::GraphPortRemoved(_) => "graph-port-removed",
            StateEvent::ForeignLinksUpdated(_) => "foreign-links-updated",
            StateEvent::SharedDevicesUpdated(_) => "shared-devices-updated",
            StateEvent::PluginUpdated(_) => "plugin-updated",
            StateEvent::PluginRemoved(_) => "plugin-removed",
            StateEvent::ConfigUpdated(_) => "config-updated",
            StateEvent::ConfigRemoved(_) => "config-removed",
            StateEvent::SessionUpdated(_) => "session-updated",
            StateEvent::SessionConfigUpdated(_) => "session-config-updated",
            StateEvent::SessionRemoved(_) => "session-removed",
            StateEvent::SessionJoined(_) => "session-joined",
            StateEvent::SessionStated => "session-stated",
            StateEvent::SessionsPresence(_) => "sessions-presence",
            StateEvent::MidiLearn(_) => "midi-learn",
            StateEvent::Peers(_) => "peers",
            StateEvent::GraphClockUpdated(_) => "graph-clock-updated",
            StateEvent::AutostartUpdated(_) => "autostart-updated",
            StateEvent::ServerUpdated(_) => "server-updated",
            StateEvent::TrackUpdated(_) => "track-updated",
            StateEvent::TrackConfigUpdated(_) => "track-config-updated",
            StateEvent::TrackRemoved(_) => "track-removed",
            StateEvent::TracksOrdered(_) => "tracks-ordered",
            StateEvent::SnippetUpdated(_) => "snippet-updated",
            StateEvent::SnippetRemoved(_) => "snippet-removed",
            StateEvent::RecordingUpdated(_) => "recording-updated",
            StateEvent::RecordingRemoved(_) => "recording-removed",
            StateEvent::TransportUpdated(_) => "transport-updated",
        }
    }
}

/// A recording track, as the server now holds it.
#[derive(Debug, Encode, Decode)]
pub struct TrackUpdatedEvent {
    /// The track being updated.
    pub track_id: TrackId,
    /// The order of the track among the lanes.
    pub order: u32,
    /// The strip it taps, and plays back into, or `None` for a lane with no
    /// tap at all.
    ///
    /// **A lane outlives the strip it was recording.** A port unplugged or a
    /// bus removed would otherwise take its takes with it, and those are the
    /// one thing here that cannot be made again — so the lane is detached and
    /// kept, ready to be pointed at something else. It records nothing and
    /// plays nothing while it is in that state, which is the honest answer to
    /// having nowhere to read from and nowhere to play into.
    pub target: Option<TrackTarget>,
    /// Where on that strip.
    pub insertion: Insertion,
    /// Which of the strip's channels reach which of the track's.
    pub channels: ChannelMap,
    /// Where its playback is summed in, or `None` for its own tap; see
    /// [`TrackFeed`].
    pub feed: Option<TrackFeed>,
    /// What it does with a take that does not fit where it feeds.
    pub fold: Fold,
    /// Whether this track is armed.
    pub armed: bool,
    /// A trim on playback; see [`SetTrackStateRequest::gain`].
    pub gain: f32,
    /// Whether this lane's playback is silenced.
    pub muted: bool,
    /// Whether this lane is soloed among the lanes; see
    /// [`SetTrackStateRequest::soloed`].
    pub soloed: bool,
}

impl TrackUpdatedEvent {
    /// Where this lane's playback is summed in: its feed, or its tap.
    ///
    /// **One question with one answer, asked in one place.** Both ends of the
    /// wire resolve it through this rather than each spelling out the fallback,
    /// because a client that read the tap where the server read the feed would
    /// be drawing a lane pointed somewhere it is not heard.
    #[inline]
    pub fn feeds(&self) -> Option<(TrackTarget, Insertion)> {
        match self.feed {
            Some(feed) => Some((feed.target, feed.insertion)),
            None => Some((self.target?, self.insertion)),
        }
    }
}

/// One of a track's configuration values.
#[derive(Debug, Encode, Decode)]
#[musli(global)]
pub struct TrackConfigUpdatedEvent {
    /// The track the value belongs to.
    pub track_id: TrackId,
    /// Which setting it is.
    pub key: ConfigKey,
    /// What is stored against it.
    pub value: Value,
}

/// A track is gone.
#[derive(Debug, Encode, Decode)]
pub struct TrackRemovedEvent {
    /// The track that was removed.
    pub track_id: TrackId,
}

/// The order of the tracks, as [`PortsOrderedEvent`] states a port's.
#[derive(Debug, Encode, Decode)]
pub struct TracksOrderedEvent {
    /// Every track and where its lane sits.
    pub orders: Vec<(TrackId, u32)>,
}

/// One take, as the server now holds it.
///
/// Carries the whole snippet rather than whichever field moved, for the reason
/// [`PluginUpdatedEvent`] does: there are only a handful of fields, a cut
/// produces one of these for each half, and a receiver applying a delta would
/// have to know which of the two halves it already had.
#[derive(Debug, Encode, Decode)]
pub struct SnippetUpdatedEvent {
    /// The snippet being updated.
    pub snippet_id: SnippetId,
    /// The track whose lane it sits in.
    pub track_id: TrackId,
    /// The recording it plays a stretch of.
    ///
    /// Several takes may name one: a cut leaves two and a copy makes a third.
    /// What that recording *is* — its rate, its width, how long it is — arrives
    /// as its own event, so a take carries the reference and not a copy.
    pub recording_id: RecordingId,
    /// Where it begins on the transport, in frames.
    pub at: u64,
    /// Where in the recording it starts, in frames. Non-zero on the second half
    /// of a cut, and on a take whose left edge has been pulled in.
    pub offset: u64,
    /// How much of the recording it plays, in frames.
    pub len: u64,
    /// Where it sits in its lane's stack. Highest is on top, and on top is what
    /// plays; see `ReorderSnippetRequest`.
    pub ord: u32,
    /// Whether the take is still being written.
    ///
    /// A snippet is announced the moment recording starts, so the lane draws the
    /// take as it grows rather than appearing when it ends. While this is set,
    /// `len` is what has been written so far and there is more coming.
    pub recording: bool,
    /// Whether this take is silenced.
    ///
    /// **A muted take is not read from the disk at all**, unlike a muted lane,
    /// which is a fader pulled to nothing. A take is either part of what the
    /// lane plays or it is not, which is the same question `recording` answers
    /// and is answered in the same place; see `tracks::store`. It is why muting
    /// one counts as an edit to the arrangement.
    pub muted: bool,
}

/// One recording: a file on the disk, and what it holds.
///
/// Its own event rather than fields on every take that names it, which is the
/// whole point of the two being separate rows: a cut and a copy add takes and
/// change nothing about the audio, and two takes cannot come to disagree about
/// how long a recording is.
#[derive(Debug, Encode, Decode)]
pub struct RecordingUpdatedEvent {
    pub recording_id: RecordingId,
    /// The name within the tracks directory, never a path.
    pub file: String,
    /// What the file holds. A recording whose rate is not the graph's is drawn
    /// but not played; see the `recordings` table.
    pub rate: u32,
    pub channels: u8,
    /// What its samples are. [`SampleFormat::Float32`] for everything livemix
    /// recorded itself, and whatever an imported file turned out to be.
    pub format: SampleFormat,
    /// How long it is, in frames.
    ///
    /// **What bounds a resize**: a take may be pulled out to the whole of its
    /// recording and no further. While a take is being written this grows with
    /// it, which is what lets the take being recorded grow too.
    pub frames: u64,
}

/// A recording is gone, and so is its file.
#[derive(Debug, Encode, Decode)]
pub struct RecordingRemovedEvent {
    pub recording_id: RecordingId,
}

/// A take is gone.
#[derive(Debug, Encode, Decode)]
pub struct SnippetRemovedEvent {
    /// The snippet that was removed.
    pub snippet_id: SnippetId,
    /// The track it was on, so a receiver can find its lane without having kept
    /// an index from snippets back to tracks.
    pub track_id: TrackId,
}

/// What the playhead is doing.
#[derive(Debug, Encode, Decode)]
pub struct TransportEvent {
    /// The transport, whole.
    pub transport: TransportState,
    /// Where recordings are being written, as the server resolved it.
    ///
    /// Reported rather than derived, for the reason `ServerEvent::bound` is: the
    /// setting may be absent, in which case the answer depends on the platform
    /// and the environment the server was started in, and a browser cannot know
    /// either. It is what the settings page shows beneath the directory it can
    /// set, and what an error about a full disk has to be able to name.
    pub directory: String,
}

/// Output samples send.
#[derive(Debug, Encode, Decode)]
pub struct SamplesBody {
    /// Samples collected, one entry per target with a level per channel.
    pub samples: Vec<(SampleTarget, MeterLevels)>,
    /// Live levels for every dynamics plugin that is processing, one entry per
    /// instance. Rides along with the meters because it is the same kind of
    /// data at the same rate, something a curve is drawn against, not state.
    pub plugins: Vec<(PluginId, PluginLevels)>,
    /// Where the playhead is, in frames, and whether it is moving.
    ///
    /// Here for the same reason the plugin levels are: it is read sixty times a
    /// second and drawn against, not agreed on. Broadcasting a position as state
    /// would be sixty state events a second, each of which every browser would
    /// have to decide whether to drop as its own.
    ///
    /// The flags ride along with it rather than only on
    /// [`StateEvent::TransportUpdated`], because a playhead that stopped moving
    /// and a transport that stopped are the same thing seen twice, and drawing
    /// them from two clocks makes the button and the ruler disagree for a tick.
    pub transport: TransportState,
}

/// A frame of frequency-domain (spectrum) magnitudes for the targets that have
/// analysis enabled.
///
/// Each entry pairs a target with magnitudes measured directly in the
/// logarithmic frequency ranges described by `bands`.
#[derive(Debug, Encode, Decode)]
pub struct SpectraBody {
    /// The graph's negotiated sample rate in Hz, or `0` if not yet known.
    pub sample_rate: u32,
    /// Shared frequency ranges for every channel block in `spectra`.
    pub bands: Vec<SpectrumBand>,
    /// The spectra collected this frame, one entry per analyzed target.
    pub spectra: Vec<Spectrum>,
}

pub const DEFAULT_SPECTRUM_BANDS: usize = 60;
pub const MAX_SPECTRUM_BANDS: usize = 160;
pub const MIN_SPECTRUM_BANDS: usize = 16;
pub const MIN_LOG_FREQUENCY: f32 = 20.0;

/// One native analyzer band's frequency range.
#[derive(Debug, Clone, Copy, PartialEq, Encode, Decode)]
pub struct SpectrumBand {
    pub lower_hz: f32,
    pub upper_hz: f32,
}

/// Construct one of the analyzer's equal-width display bands.
///
/// The first band covers DC through 20 Hz. The rest are constant-ratio bands
/// through Nyquist, so a view can reserve one slot for the zero-frequency
/// origin and use a logarithmic axis everywhere above it.
pub fn spectrum_band(index: usize, bands: usize, sample_rate: u32) -> SpectrumBand {
    let bands = bands.clamp(MIN_SPECTRUM_BANDS, MAX_SPECTRUM_BANDS);
    let index = index.min(bands - 1);
    let nyquist = sample_rate as f32 * 0.5;

    if nyquist <= MIN_LOG_FREQUENCY {
        let width = nyquist / bands as f32;
        return SpectrumBand {
            lower_hz: index as f32 * width,
            upper_hz: (index + 1) as f32 * width,
        };
    }

    if index == 0 {
        return SpectrumBand {
            lower_hz: 0.0,
            upper_hz: MIN_LOG_FREQUENCY,
        };
    }

    let logarithmic = bands - 1;
    let ratio = nyquist / MIN_LOG_FREQUENCY;
    let at = |edge: usize| MIN_LOG_FREQUENCY * ratio.powf(edge as f32 / logarithmic as f32);

    SpectrumBand {
        lower_hz: at(index - 1),
        upper_hz: at(index),
    }
}

/// One analyzed target's magnitudes for a single frame.
///
/// A stereo target is analyzed a channel at a time, so `bins` holds each
/// channel's magnitudes one after another and `channels` says how many. The
/// count travels with the data rather than being inferred from the target's
/// layout, so a frame is always split the way it was actually produced, even
/// across the moment a port's layout changes.
#[derive(Debug, Encode, Decode)]
pub struct Spectrum {
    /// The target the magnitudes belong to.
    pub target: SampleTarget,
    /// Where on that target's strip the analyzer tapped.
    ///
    /// A target can be analysed at more than one point at once (a strip's own
    /// analyzer where its meter reads, and a plugin's where that plugin sits),
    /// so a frame may carry several entries for one target and this is what
    /// tells them apart.
    pub insertion: Insertion,
    /// How many channels' worth of magnitudes `magnitudes` holds.
    pub channels: u32,
    /// Per-band magnitudes, `channels` blocks of equal length.
    pub magnitudes: Vec<f32>,
}
