use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::hash::Hash;
use std::rc::Rc;

use api::{
    BusId, Channel, ChannelMap, Color, ControlGroupId, ControlTarget, Direction, GraphLinkId,
    Insertion, Kind, Link, MeterLevels, PortId, SampleTarget,
};

#[derive(Debug)]
pub(crate) struct Bus {
    pub(crate) id: BusId,
    pub(crate) order: u32,
    pub(crate) name: String,
    /// The channel layout of the bus, which is the default routing its links
    /// take. A link with an explicit channel map overrides it.
    pub(crate) kind: Kind,
    pub(crate) gain: f32,
    /// How the bus's output sits between its channels, from -1 (fully left)
    /// through 0 (centred) to +1 (fully right). Only a stereo bus applies it.
    pub(crate) balance: f32,
    /// Whether spectrum analysis is enabled for this bus's links.
    pub(crate) analyze: bool,
    pub(crate) links: HashMap<Link, BusLink>,
}

#[derive(Debug)]
pub(crate) struct Port {
    /// The direction of the port.
    pub(crate) direction: Direction,
    /// The server-side port id.
    pub(crate) id: PortId,
    /// The port order.
    pub(crate) order: u32,
    /// The name of the port.
    pub(crate) name: String,
    /// The channel of the port.
    pub(crate) channel: Channel,
    /// The channel layout of the port.
    pub(crate) kind: Kind,
    /// The color of the port.
    pub(crate) color: Color,
    /// Whether spectrum analysis is enabled for this port.
    pub(crate) analyze: bool,
    /// Where the port's meter (and analyzer) taps its signal.
    pub(crate) meter: Insertion,
    /// The input trim, as a linear gain. Only an input port applies it.
    pub(crate) trim: f32,
    /// How the port's signal sits between its channels. Only a stereo port
    /// applies it.
    pub(crate) balance: f32,
    /// The knob associated with the port.
    pub(crate) slider: BusLink,
}

impl Port {
    /// The label for one channel of this port.
    ///
    /// A stereo port is patched and routed a side at a time, so each side names
    /// itself; a mono port is just its name.
    pub(crate) fn channel_label(&self, channel: usize) -> String {
        if !self.kind.is_stereo() {
            return self.name.clone();
        }

        let side = if channel == 0 { "L" } else { "R" };
        format!("{} {side}", self.name)
    }

    /// The channels of this port, as indices.
    #[inline]
    pub(crate) fn channels(&self) -> std::ops::Range<usize> {
        0..self.kind.channels()
    }
}

#[derive(Debug, Default)]
pub(crate) struct BusLink {
    pub(crate) enabled: bool,
    pub(crate) gain: f32,
    pub(crate) mute: bool,
    pub(crate) solo: bool,
    /// Where the link's meter (and analyzer) taps its signal.
    pub(crate) meter: Insertion,
    /// Where this route injects the source signal, relative to the source fader.
    pub(crate) insertion: Insertion,
    /// Which source channels feed which destination channels.
    pub(crate) channels: ChannelMap,
}

/// A persistent link between a livemix port and an external PipeWire port.
///
/// The link's direction is that of its livemix `port`, so it is not stored here.
/// Only the fields the matrix keys on are kept; the rest of the server model
/// (object path, enabled flag) is not needed by the patchbay view.
#[derive(Debug, Clone)]
pub(crate) struct GraphLink {
    pub(crate) port: PortId,
    /// Which channel of that port the link attaches to; `0` for a mono port.
    pub(crate) channel: u32,
    pub(crate) node_name: String,
    pub(crate) port_name: String,
}

/// A live PipeWire link the backend maintains for a graph link.
#[derive(Debug, Clone)]
pub(crate) struct RuntimeLink {
    pub(crate) graph_link: GraphLinkId,
    pub(crate) node_id: u32,
    pub(crate) node_label: Option<String>,
    pub(crate) active: bool,
}

/// An external port discovered in the live PipeWire graph.
#[derive(Debug, Clone)]
pub(crate) struct ExternalPort {
    /// The `node.name`; identity used for links and grouping.
    pub(crate) node_name: String,
    /// A friendlier display name (`node.description`), if available.
    pub(crate) node_label: Option<String>,
    pub(crate) port_name: String,
    pub(crate) direction: Direction,
    pub(crate) object_path: Option<String>,
}

#[derive(Default, Debug, Clone)]
pub(crate) struct LocalControlGroup {
    pub(crate) targets: BTreeSet<ControlTarget>,
}

#[derive(Debug)]
pub(crate) struct ControlGroups {
    groups: BTreeMap<ControlGroupId, LocalControlGroup>,
    membership: HashMap<ControlTarget, BTreeSet<ControlGroupId>>,
}

impl ControlGroups {
    #[inline]
    fn new() -> Self {
        Self {
            groups: BTreeMap::new(),
            membership: HashMap::new(),
        }
    }

    #[inline]
    pub(crate) fn groups_of(&self, target: ControlTarget) -> &BTreeSet<ControlGroupId> {
        static EMPTY: BTreeSet<ControlGroupId> = BTreeSet::new();
        self.membership.get(&target).map(|v| v).unwrap_or(&EMPTY)
    }

    #[inline]
    pub(crate) fn groups(&self) -> &BTreeMap<ControlGroupId, LocalControlGroup> {
        &self.groups
    }

    #[inline]
    pub(crate) fn get(&self, group_id: ControlGroupId) -> Option<&LocalControlGroup> {
        self.groups.get(&group_id)
    }

    #[inline]
    pub(crate) fn create_group(&mut self, group_id: ControlGroupId, target: ControlTarget) {
        let group = LocalControlGroup {
            targets: std::iter::once(target).collect(),
        };
        self.groups.insert(group_id, group);
        self.membership.entry(target).or_default().insert(group_id);
    }

    #[inline]
    pub(crate) fn assign_to_control_group(
        &mut self,
        group_id: ControlGroupId,
        target: ControlTarget,
    ) {
        let group = self.groups.entry(group_id).or_default();
        group.targets.insert(target);
        self.membership.entry(target).or_default().insert(group_id);
    }

    #[inline]
    pub(crate) fn unassign_from_control_group(
        &mut self,
        group_id: ControlGroupId,
        target: ControlTarget,
    ) {
        let Some(group) = self.groups.get_mut(&group_id) else {
            return;
        };

        group.targets.remove(&target);

        if group.targets.is_empty() {
            self.groups.remove(&group_id);
        }

        if let Some(memberships) = self.membership.get_mut(&target) {
            memberships.remove(&group_id);

            if memberships.is_empty() {
                self.membership.remove(&target);
            }
        }
    }

    #[inline]
    pub(crate) fn remove_target_from_all_groups(&mut self, target: ControlTarget) {
        let Some(group_ids) = self.membership.remove(&target) else {
            return;
        };

        for group_id in group_ids {
            let Some(group) = self.groups.get_mut(&group_id) else {
                return;
            };

            group.targets.remove(&target);

            if group.targets.is_empty() {
                self.groups.remove(&group_id);
            }
        }
    }
}

/// One target's latest magnitudes, holding every analyzed channel end to end.
#[derive(Debug)]
struct TargetSpectrum {
    /// How many equal-length blocks `bins` is divided into.
    channels: usize,
    /// Every channel's magnitudes, concatenated.
    bins: Vec<f32>,
}

impl TargetSpectrum {
    /// The magnitudes belonging to one channel.
    #[inline]
    fn channel(&self, channel: usize) -> Option<&[f32]> {
        if channel >= self.channels {
            return None;
        }

        let per = self.bins.len().checked_div(self.channels)?;
        self.bins.get(channel * per..channel.checked_add(1)? * per)
    }
}

#[derive(Debug)]
pub(crate) struct Samples {
    data: HashMap<SampleTarget, MeterLevels>,
    spectra: HashMap<SampleTarget, TargetSpectrum>,
    /// The graph's sample rate in Hz as of the latest spectra frame, used to
    /// label spectrum bin frequencies. Zero until the first frame arrives.
    sample_rate: u32,
}

impl Samples {
    fn new() -> Self {
        Self {
            data: HashMap::new(),
            spectra: HashMap::new(),
            sample_rate: 0,
        }
    }

    #[inline]
    pub(crate) fn replace(&mut self, samples: &[(SampleTarget, MeterLevels)]) {
        for (id, value) in samples {
            self.data.insert(*id, *value);
        }
    }

    /// The levels of every channel of a target, silent if it has not reported.
    #[inline]
    pub(crate) fn get(&self, id: SampleTarget) -> MeterLevels {
        self.data.get(&id).copied().unwrap_or_default()
    }

    /// Replace the per-target spectrum magnitudes for the targets in `spectra`,
    /// recording the graph sample rate the frame was measured at.
    #[inline]
    pub(crate) fn replace_spectra(&mut self, sample_rate: u32, spectra: &[api::Spectrum]) {
        self.sample_rate = sample_rate;

        for s in spectra {
            self.spectra.insert(
                s.target,
                TargetSpectrum {
                    channels: s.channels as usize,
                    bins: s.bins.clone(),
                },
            );
        }
    }

    /// How many channels the target published in its latest frame, or zero if it
    /// has not published one.
    #[inline]
    pub(crate) fn spectrum_channels(&self, id: SampleTarget) -> usize {
        self.spectra.get(&id).map(|s| s.channels).unwrap_or(0)
    }

    /// The latest magnitudes for one channel of a target, if it published that
    /// channel.
    #[inline]
    pub(crate) fn spectrum(&self, id: SampleTarget, channel: usize) -> Option<&[f32]> {
        self.spectra.get(&id)?.channel(channel)
    }

    /// The graph sample rate (Hz) of the latest spectra frame, or `0` if none
    /// has arrived yet.
    #[inline]
    pub(crate) fn sample_rate(&self) -> u32 {
        self.sample_rate
    }
}

pub(crate) trait Identifiable<I> {
    /// Get the port id.
    fn id(&self) -> &I;

    /// Get the order specification for the item.
    fn order(&self) -> u32;
}

impl Identifiable<PortId> for Port {
    #[inline]
    fn id(&self) -> &PortId {
        &self.id
    }

    #[inline]
    fn order(&self) -> u32 {
        self.order
    }
}

impl Identifiable<BusId> for Bus {
    #[inline]
    fn id(&self) -> &BusId {
        &self.id
    }

    #[inline]
    fn order(&self) -> u32 {
        self.order
    }
}

pub(crate) struct Occupied<'a, T> {
    entry: &'a mut T,
}

impl<'a, T> Occupied<'a, T> {
    /// Coerce into the mutable entry.
    pub(crate) fn into_mut(self) -> &'a mut T {
        self.entry
    }
}

pub(crate) struct Vacant<'a, I, T> {
    collection: &'a mut ById<I, T>,
}

impl<'a, I, T> Vacant<'a, I, T>
where
    T: Identifiable<I>,
    I: Copy + Hash + Eq + Ord,
{
    pub(crate) fn insert(self, value: T) -> &'a mut T {
        let at = self.collection.data.len();
        self.collection.data.push(value);
        self.collection.sort();
        &mut self.collection.data[at]
    }
}

pub enum Entry<'a, I, T> {
    Occupied(Occupied<'a, T>),
    Vacant(Vacant<'a, I, T>),
}

#[derive(Debug)]
pub(crate) struct ById<I, T> {
    data: Vec<T>,
    mapping: HashMap<I, usize>,
}

impl<I, T> ById<I, T> {
    fn new() -> Self {
        Self {
            data: Vec::new(),
            mapping: HashMap::new(),
        }
    }

    /// Get the length of the collection.
    #[inline]
    pub(crate) fn len(&self) -> usize {
        self.data.len()
    }

    /// Test if the collection is empty.
    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.data.is_empty()
    }

    /// Clear the current collection.
    #[inline]
    pub(crate) fn clear(&mut self) {
        self.data.clear();
        self.mapping.clear();
    }

    /// Iterate over the collection.
    #[inline]
    pub(crate) fn values(&self) -> impl Iterator<Item = &T> {
        self.data.iter()
    }
}

impl<I, T> ById<I, T>
where
    T: Identifiable<I>,
    I: Copy + Hash + Eq + Ord,
{
    pub(crate) fn entry(&mut self, id: I) -> Entry<'_, I, T> {
        if let Some(&index) = self.mapping.get(&id) {
            Entry::Occupied(Occupied {
                entry: &mut self.data[index],
            })
        } else {
            Entry::Vacant(Vacant { collection: self })
        }
    }

    #[inline]
    pub(crate) fn get(&self, id: &I) -> Option<&T> {
        self.mapping.get(id).and_then(|&index| self.data.get(index))
    }

    #[inline]
    pub(crate) fn get_mut(&mut self, id: &I) -> Option<&mut T> {
        self.mapping
            .get(id)
            .and_then(|&index| self.data.get_mut(index))
    }

    #[inline]
    pub(crate) fn sort(&mut self) {
        self.data.sort_by_key(|p| (p.order(), *p.id()));
        self.mapping.clear();

        for (index, p) in self.data.iter().enumerate() {
            self.mapping.insert(*p.id(), index);
        }
    }

    #[inline]
    pub(crate) fn remove(&mut self, id: &I) -> Option<T> {
        let index = self.mapping.remove(id)?;
        Some(self.data.remove(index))
    }
}

struct GlobalSamplesState {
    samples: RefCell<Samples>,
}

impl GlobalSamplesState {
    pub(crate) fn new() -> Self {
        Self {
            samples: RefCell::new(Samples::new()),
        }
    }
}

#[derive(Clone)]
pub(crate) struct GlobalSamples {
    state: Rc<GlobalSamplesState>,
    version: u64,
}

impl GlobalSamples {
    #[inline]
    pub(crate) fn new() -> Self {
        Self {
            state: Rc::new(GlobalSamplesState::new()),
            version: 0,
        }
    }

    #[inline]
    pub(crate) fn bump(&mut self) {
        self.version = self.version.wrapping_add(1);
    }

    #[inline]
    pub(crate) fn samples(&self) -> &RefCell<Samples> {
        &self.state.samples
    }
}

impl PartialEq<GlobalSamples> for GlobalSamples {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.version == other.version
    }
}

#[derive(Debug, Default)]
pub(crate) struct GlobalTimings {
    pub(crate) sum: u64,
    pub(crate) count: u64,
    pub(crate) min: u64,
    pub(crate) max: u64,
    pub(crate) health: GlobalHealth,
}

/// DSP health counters, mirrored from the backend as monotonic cumulative
/// totals. "Reset" in the UI is a baseline subtraction (see [`Self::since`]),
/// so the backend never has to be told to zero them.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct GlobalHealth {
    pub(crate) input_xruns: u64,
    pub(crate) output_xruns: u64,
    pub(crate) input_size_mismatch: u64,
    pub(crate) output_size_mismatch: u64,
    pub(crate) output_stalled: u64,
    pub(crate) output_inactive: u64,
}

impl GlobalHealth {
    /// This snapshot relative to an earlier `baseline`, per counter, saturating
    /// at zero. Used to show "events since the last reset".
    pub(crate) fn since(&self, baseline: &GlobalHealth) -> GlobalHealth {
        GlobalHealth {
            input_xruns: self.input_xruns.saturating_sub(baseline.input_xruns),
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
        }
    }

    /// Total glitch events; zero means clean.
    pub(crate) fn total(&self) -> u64 {
        self.input_xruns
            + self.output_xruns
            + self.input_size_mismatch
            + self.output_size_mismatch
            + self.output_stalled
            + self.output_inactive
    }
}

impl GlobalTimings {
    pub(crate) fn average(&self) -> u64 {
        if self.count == 0 {
            0
        } else {
            self.sum / self.count
        }
    }
}

#[derive(Debug)]
struct GlobalState {
    ports: RefCell<ById<PortId, Port>>,
    buses: RefCell<ById<BusId, Bus>>,
    timings: RefCell<GlobalTimings>,
    control_groups: RefCell<ControlGroups>,
    graph_links: RefCell<BTreeMap<GraphLinkId, GraphLink>>,
    external_ports: RefCell<BTreeMap<(String, String), ExternalPort>>,
    runtime_links: RefCell<Vec<RuntimeLink>>,
}

impl GlobalState {
    #[inline]
    pub(crate) fn new() -> Self {
        Self {
            ports: RefCell::new(ById::new()),
            buses: RefCell::new(ById::new()),
            timings: RefCell::new(GlobalTimings::default()),
            control_groups: RefCell::new(ControlGroups::new()),
            graph_links: RefCell::new(BTreeMap::new()),
            external_ports: RefCell::new(BTreeMap::new()),
            runtime_links: RefCell::new(Vec::new()),
        }
    }
}

#[derive(Clone)]
pub(crate) struct Global {
    state: Rc<GlobalState>,
    version: u64,
}

impl Global {
    #[inline]
    pub(crate) fn new() -> Self {
        Self {
            state: Rc::new(GlobalState::new()),
            version: 0,
        }
    }

    #[inline]
    pub(crate) fn bump(&mut self) {
        self.version = self.version.wrapping_add(1);
    }

    #[inline]
    pub(crate) fn ports(&self) -> &RefCell<ById<PortId, Port>> {
        &self.state.ports
    }

    #[inline]
    pub(crate) fn buses(&self) -> &RefCell<ById<BusId, Bus>> {
        &self.state.buses
    }

    #[inline]
    pub(crate) fn timings(&self) -> &RefCell<GlobalTimings> {
        &self.state.timings
    }

    #[inline]
    pub(crate) fn control_groups(&self) -> &RefCell<ControlGroups> {
        &self.state.control_groups
    }

    #[inline]
    pub(crate) fn graph_links(&self) -> &RefCell<BTreeMap<GraphLinkId, GraphLink>> {
        &self.state.graph_links
    }

    #[inline]
    pub(crate) fn external_ports(&self) -> &RefCell<BTreeMap<(String, String), ExternalPort>> {
        &self.state.external_ports
    }

    #[inline]
    pub(crate) fn runtime_links(&self) -> &RefCell<Vec<RuntimeLink>> {
        &self.state.runtime_links
    }
}

impl PartialEq<Global> for Global {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.version == other.version
    }
}
