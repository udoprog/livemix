use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::hash::Hash;
use std::rc::Rc;

use api::{
    BusId, ChainHost, Channel, ChannelMap, ConfigField, ConfigKey, ConfigValue, ControlGroupId,
    ControlTarget, Direction, GraphLinkId, Insertion, Kind, MeterLevels, PluginId, PluginKind,
    PluginLevels, PortId, SampleTarget, SessionId, Style,
};

/// Replace a field with a decoded value, reporting whether it changed anything.
///
/// A value that did not decode leaves the field alone: the surface keeps
/// whatever it had rather than reverting to a default it was never told about.
fn set<T>(field: &mut T, value: Option<T>) -> bool
where
    T: PartialEq,
{
    match value {
        Some(value) if *field != value => {
            *field = value;
            true
        }
        _ => false,
    }
}

/// One saved way of looking at the mixer, as the picker lists it.
///
/// Everyone sees every session; what a session is *showing* is only ever the
/// one this client has joined, and that arrives as ordinary configuration.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Session {
    pub(crate) id: SessionId,
    pub(crate) name: String,
    /// The colours it is drawn with, the same pair a mixer strip carries.
    pub(crate) style: Style,
}

impl Session {
    /// A session as it stands before its name and colours have arrived.
    pub(crate) fn new(id: SessionId) -> Self {
        Self {
            id,
            name: String::new(),
            style: Style::default(),
        }
    }

    /// Apply one configuration value, reporting whether it changed anything.
    pub(crate) fn set_config(&mut self, key: ConfigKey, value: &ConfigValue) -> bool {
        let Some(field) = ConfigField::from_key(&key) else {
            return false;
        };

        match field {
            ConfigField::Name => set(&mut self.name, api::as_name(value).map(str::to_owned)),
            ConfigField::Color | ConfigField::TextColor => self.style.set_config(field, value),
            _ => false,
        }
    }

    /// Where this session sits in the picker.
    ///
    /// The default session leads, always, so the one that is always there is
    /// always in the same place. The rest read as a list of names.
    pub(crate) fn order(&self) -> (bool, String, SessionId) {
        (!self.id.is_default(), self.name.to_lowercase(), self.id)
    }
}

#[derive(Debug)]
pub(crate) struct Bus {
    pub(crate) id: BusId,
    pub(crate) order: u32,
    pub(crate) name: String,
    /// The colours the bus is drawn with.
    pub(crate) style: Style,
    /// The channel layout of the bus: how wide its mix is, and the default
    /// routing the links on either side of it take. A link with an explicit
    /// channel map overrides it.
    pub(crate) kind: Kind,
    /// Whether spectrum analysis is enabled for the bus itself. Each source
    /// feeding the bus carries its own.
    pub(crate) analyze: bool,
    /// Where the bus's meter (and analyzer) taps its signal.
    pub(crate) meter: Insertion,
    /// How the finished mix sits between the bus's channels. Only a stereo bus
    /// applies it.
    pub(crate) balance: f32,
    /// The bus fader, carrying the same state as any other fader.
    pub(crate) fader: Fader,
    /// The sources feeding the bus, keyed by input port.
    pub(crate) inputs: HashMap<PortId, BusInput>,
    /// The destinations the mix is delivered to, keyed by output port.
    pub(crate) outputs: HashMap<PortId, BusOutput>,
}

impl Bus {
    /// Apply one configuration value, reporting whether it changed anything.
    ///
    /// A key this build has no field for leaves the bus alone: the surface
    /// simply has nothing to draw with it.
    pub(crate) fn set_config(&mut self, key: ConfigKey, value: &ConfigValue) -> bool {
        let Some(field) = ConfigField::from_key(&key) else {
            return false;
        };

        match field {
            ConfigField::Name => set(&mut self.name, api::as_name(value).map(str::to_owned)),
            ConfigField::Color | ConfigField::TextColor => self.style.set_config(field, value),
            _ => false,
        }
    }

    /// The bus channels, as indices.
    #[inline]
    pub(crate) fn channels(&self) -> std::ops::Range<usize> {
        0..self.kind.channels()
    }

    /// The label for one channel of this bus.
    ///
    /// A mono bus is just its name; a stereo one names its sides, the same way a
    /// stereo port does.
    pub(crate) fn channel_label(&self, channel: usize) -> String {
        if !self.kind.is_stereo() {
            return self.name.clone();
        }

        let side = if channel == 0 { "L" } else { "R" };
        format!("{} {side}", self.name)
    }

    /// The assignments an input link shows in the routing matrix: what it
    /// actually delivers, or nothing at all when it is disabled.
    pub(crate) fn input_delivery(&self, from: &Port) -> ChannelMap {
        match self.inputs.get(&from.id) {
            Some(input) if input.enabled => input
                .channels
                .resolve(from.kind.channels(), self.kind.channels()),
            _ => ChannelMap::NONE,
        }
    }

    /// The assignments an output link shows in the routing matrix. A
    /// destination that was never routed has no row, which is the same as one
    /// that assigns nothing.
    pub(crate) fn output_delivery(&self, to: &Port) -> ChannelMap {
        match self.outputs.get(&to.id) {
            Some(output) => output
                .channels
                .resolve(self.kind.channels(), to.kind.channels()),
            None => ChannelMap::NONE,
        }
    }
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
    /// The colours the port is drawn with.
    pub(crate) style: Style,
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
    pub(crate) fader: Fader,
}

impl Port {
    /// Apply one configuration value. See [`Bus::set_config`].
    pub(crate) fn set_config(&mut self, key: ConfigKey, value: &ConfigValue) -> bool {
        let Some(field) = ConfigField::from_key(&key) else {
            return false;
        };

        match field {
            ConfigField::Name => set(&mut self.name, api::as_name(value).map(str::to_owned)),
            ConfigField::Channel => set(&mut self.channel, api::as_channel(value)),
            ConfigField::Color | ConfigField::TextColor => self.style.set_config(field, value),
            _ => false,
        }
    }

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

/// The state every fader carries, whatever it sits on.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub(crate) struct Fader {
    pub(crate) gain: f32,
    pub(crate) mute: bool,
    pub(crate) solo: bool,
}

/// One source feeding a bus.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct BusInput {
    pub(crate) enabled: bool,
    /// The link's own fader, ahead of the bus fader.
    pub(crate) fader: Fader,
    /// How the source sits between the bus channels it is delivered into, from
    /// -1 (fully left) through 0 (centred) to +1 (fully right).
    pub(crate) balance: f32,
    /// Whether spectrum analysis is enabled for this link alone.
    pub(crate) analyze: bool,
    /// Where the link's meter (and analyzer) taps its signal.
    pub(crate) meter: Insertion,
    /// Where this route reads the source signal, relative to the source fader.
    pub(crate) insertion: Insertion,
    /// Which source channels feed which channels of the bus.
    pub(crate) channels: ChannelMap,
}

/// One destination the bus mix is delivered to.
///
/// The mix has already passed the bus fader and its chains by the time it
/// gets here, so a destination is nothing but a channel assignment.
#[derive(Debug, Default)]
pub(crate) struct BusOutput {
    pub(crate) channels: ChannelMap,
}

/// One instantiated plugin in a chain.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Plugin {
    pub(crate) id: PluginId,
    pub(crate) kind: PluginKind,
    /// Which of the host's two chains it sits in.
    pub(crate) insertion: Insertion,
    /// Its position within the host's chain.
    pub(crate) order: u32,
    /// Whether it processes, as opposed to being bypassed in place.
    pub(crate) enabled: bool,
    /// Every setting the server has for it, keyed by parameter key.
    pub(crate) settings: BTreeMap<String, ConfigValue>,
}

impl Plugin {
    /// This plugin's parameters, in the order the server indexes them.
    #[inline]
    pub(crate) fn params(&self) -> &'static [dsp::ParamDesc] {
        dsp::descriptor(self.kind).params
    }

    /// The current value of one parameter, as the number a control works in.
    ///
    /// A parameter with nothing stored for it falls back to its default, so a
    /// plugin from before the parameter existed still draws correctly.
    #[inline]
    pub(crate) fn value(&self, param: &dsp::ParamDesc) -> f32 {
        match self.settings.get(param.key) {
            Some(value) => param.decode(value),
            None => param.default,
        }
    }

    /// The value of a parameter by its dense index.
    #[inline]
    pub(crate) fn at(&self, index: usize) -> f32 {
        match self.params().get(index) {
            Some(param) => self.value(param),
            None => 0.0,
        }
    }

    /// Whether a toggle parameter is on.
    #[inline]
    pub(crate) fn flag(&self, index: usize) -> bool {
        self.at(index) >= 0.5
    }
}

/// Every host's plugin chain, as the server describes them.
#[derive(Debug, Default)]
pub(crate) struct Plugins {
    chains: BTreeMap<ChainHost, Vec<Plugin>>,
}

impl Plugins {
    /// Drop all cached chains before an initial snapshot is replayed.
    #[inline]
    pub(crate) fn clear(&mut self) {
        self.chains.clear();
    }

    /// Insert or replace a plugin, keeping its host's chain in order.
    ///
    /// Reports whether anything actually changed, so a re-state that repeats
    /// what is already held costs nothing beyond the comparison.
    pub(crate) fn update(&mut self, host: ChainHost, plugin: Plugin) -> bool {
        let chain = self.chains.entry(host).or_default();

        match chain.iter_mut().find(|p| p.id == plugin.id) {
            Some(existing) if *existing == plugin => return false,
            Some(existing) => *existing = plugin,
            None => chain.push(plugin),
        }

        chain.sort_by_key(|p| (p.order, p.id));
        true
    }

    /// Remove a plugin, and its host's chain if that was the last of it.
    pub(crate) fn remove(&mut self, host: ChainHost, id: PluginId) {
        let Some(chain) = self.chains.get_mut(&host) else {
            return;
        };

        chain.retain(|p| p.id != id);

        if chain.is_empty() {
            self.chains.remove(&host);
        }
    }

    /// Drop everything a host had.
    pub(crate) fn remove_host(&mut self, host: ChainHost) {
        self.chains.remove(&host);
    }

    /// One plugin of a host's chain, to be edited in place.
    ///
    /// A parameter edit is applied here as it is sent, so an edit computed from
    /// what the last one left behind reads what was actually written rather than
    /// what the server last got round to confirming. The server's echo replaces
    /// the whole plugin either way, so it remains what decides.
    pub(crate) fn get_mut(&mut self, host: ChainHost, id: PluginId) -> Option<&mut Plugin> {
        self.chains
            .get_mut(&host)?
            .iter_mut()
            .find(|plugin| plugin.id == id)
    }

    /// A host's whole chain, in order.
    #[inline]
    pub(crate) fn chain(&self, host: ChainHost) -> &[Plugin] {
        self.chains
            .get(&host)
            .map(Vec::as_slice)
            .unwrap_or_default()
    }

    /// Number of engaged effects on a host, across both insertion points.
    #[inline]
    pub(crate) fn enabled_count(&self, host: ChainHost) -> usize {
        self.chain(host)
            .iter()
            .filter(|plugin| plugin.enabled)
            .count()
    }

    /// A host's chain at one insertion point.
    pub(crate) fn at(
        &self,
        host: ChainHost,
        insertion: Insertion,
    ) -> impl Iterator<Item = &Plugin> {
        self.chain(host)
            .iter()
            .filter(move |p| p.insertion.is_post_fader() == insertion.is_post_fader())
    }

    /// Every engaged equalizer on a host, which is what the analyzer overlays.
    pub(crate) fn equalizers(&self, host: ChainHost) -> impl Iterator<Item = &Plugin> {
        self.chain(host)
            .iter()
            .filter(|p| p.enabled && p.kind == PluginKind::Eq)
    }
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
    /// How many equal-length blocks `magnitudes` is divided into.
    channels: usize,
    /// Every channel's magnitudes, concatenated.
    magnitudes: Vec<f32>,
}

impl TargetSpectrum {
    /// The magnitudes belonging to one channel.
    #[inline]
    fn channel(&self, channel: usize) -> Option<&[f32]> {
        if channel >= self.channels {
            return None;
        }

        let per = self.magnitudes.len().checked_div(self.channels)?;
        self.magnitudes
            .get(channel * per..channel.checked_add(1)? * per)
    }
}

#[derive(Debug)]
pub(crate) struct Samples {
    data: HashMap<SampleTarget, MeterLevels>,
    spectra: HashMap<SampleTarget, TargetSpectrum>,
    /// What each dynamics plugin is doing right now, for its transfer curve.
    /// Arrives alongside the meters because it changes at the same rate.
    plugins: HashMap<PluginId, PluginLevels>,
    /// The graph's sample rate in Hz as of the latest spectra frame, used to
    /// define the spectrum's Nyquist limit. Zero until the first frame arrives.
    sample_rate: u32,
    /// Native logarithmic frequency ranges shared by every spectrum channel.
    spectrum_bands: Vec<api::SpectrumBand>,
}

impl Samples {
    fn new() -> Self {
        Self {
            data: HashMap::new(),
            spectra: HashMap::new(),
            plugins: HashMap::new(),
            sample_rate: 0,
            spectrum_bands: Vec::new(),
        }
    }

    #[inline]
    pub(crate) fn replace(&mut self, samples: &[(SampleTarget, MeterLevels)]) {
        for (id, value) in samples {
            self.data.insert(*id, *value);
        }
    }

    /// Replace the operating point of every plugin that reported one.
    #[inline]
    pub(crate) fn replace_plugins(&mut self, plugins: &[(PluginId, PluginLevels)]) {
        for (id, value) in plugins {
            self.plugins.insert(*id, *value);
        }
    }

    /// What a plugin is doing right now, at rest if it has not reported.
    #[inline]
    pub(crate) fn plugin(&self, id: PluginId) -> PluginLevels {
        self.plugins.get(&id).copied().unwrap_or_default()
    }

    /// The levels of every channel of a target, silent if it has not reported.
    #[inline]
    pub(crate) fn get(&self, id: SampleTarget) -> MeterLevels {
        self.data.get(&id).copied().unwrap_or_default()
    }

    /// Replace the per-target spectrum magnitudes for the targets in `spectra`,
    /// recording the graph sample rate the frame was measured at.
    #[inline]
    pub(crate) fn replace_spectra(
        &mut self,
        sample_rate: u32,
        bands: &[api::SpectrumBand],
        spectra: &[api::Spectrum],
    ) {
        self.sample_rate = sample_rate;
        self.spectrum_bands.clear();
        self.spectrum_bands.extend_from_slice(bands);
        // Every wire frame is a complete snapshot. Clearing also prevents a
        // target's previous-resolution magnitudes from surviving the brief
        // transition while the audio thread rebuilds its filter bank.
        self.spectra.clear();

        for s in spectra {
            self.spectra.insert(
                s.target,
                TargetSpectrum {
                    channels: s.channels as usize,
                    magnitudes: s.magnitudes.clone(),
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

    #[inline]
    pub(crate) fn spectrum_bands(&self) -> &[api::SpectrumBand] {
        &self.spectrum_bands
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

    /// Iterate mutably over the collection. Order is fixed by [`Self::sort`], so
    /// this must not touch anything the ordering is derived from.
    #[inline]
    pub(crate) fn values_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.data.iter_mut()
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

/// What the graph clock is doing, mirrored from the server.
///
/// Held as the wire event rather than unpacked into a model of its own: every
/// field is a reading with nothing derived from it, and the one thing the UI
/// does compute, the latency a quantum amounts to, needs two of them together.
pub(crate) type GlobalClock = api::GraphClockEvent;

/// Whether livemix starts with the desktop session, mirrored from the server.
///
/// Held as the wire event for the same reason the clock is: both readings come
/// from outside livemix and neither has anything derived from it. The server
/// re-reads it rather than remembering it, so this follows a change made in the
/// desktop's own startup settings as readily as one made here.
pub(crate) type GlobalAutostart = api::AutostartEvent;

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
    configs: RefCell<BTreeMap<String, String>>,
    /// The settings of the session this client has joined, kept apart from the
    /// machine's own so that leaving a session can drop all of them at once
    /// without having to know which is which.
    session_configs: RefCell<BTreeMap<String, String>>,
    sessions: RefCell<BTreeMap<SessionId, Session>>,
    /// How many clients each session is holding. A session nobody is in is
    /// absent rather than zero.
    session_presence: RefCell<BTreeMap<SessionId, u32>>,
    ports: RefCell<ById<PortId, Port>>,
    buses: RefCell<ById<BusId, Bus>>,
    timings: RefCell<GlobalTimings>,
    clock: RefCell<GlobalClock>,
    autostart: RefCell<GlobalAutostart>,
    control_groups: RefCell<ControlGroups>,
    graph_links: RefCell<BTreeMap<GraphLinkId, GraphLink>>,
    external_ports: RefCell<BTreeMap<(String, String), ExternalPort>>,
    runtime_links: RefCell<Vec<RuntimeLink>>,
    plugins: RefCell<Plugins>,
}

impl GlobalState {
    #[inline]
    pub(crate) fn new() -> Self {
        Self {
            configs: RefCell::new(BTreeMap::new()),
            session_configs: RefCell::new(BTreeMap::new()),
            sessions: RefCell::new(BTreeMap::new()),
            session_presence: RefCell::new(BTreeMap::new()),
            ports: RefCell::new(ById::new()),
            buses: RefCell::new(ById::new()),
            timings: RefCell::new(GlobalTimings::default()),
            clock: RefCell::new(GlobalClock::default()),
            autostart: RefCell::new(GlobalAutostart::default()),
            control_groups: RefCell::new(ControlGroups::new()),
            graph_links: RefCell::new(BTreeMap::new()),
            external_ports: RefCell::new(BTreeMap::new()),
            runtime_links: RefCell::new(Vec::new()),
            plugins: RefCell::new(Plugins::default()),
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
    pub(crate) fn configs(&self) -> &RefCell<BTreeMap<String, String>> {
        &self.state.configs
    }

    #[inline]
    pub(crate) fn session_configs(&self) -> &RefCell<BTreeMap<String, String>> {
        &self.state.session_configs
    }

    #[inline]
    pub(crate) fn sessions(&self) -> &RefCell<BTreeMap<SessionId, Session>> {
        &self.state.sessions
    }

    #[inline]
    pub(crate) fn session_presence(&self) -> &RefCell<BTreeMap<SessionId, u32>> {
        &self.state.session_presence
    }

    /// Every session, in the order the picker lists them.
    pub(crate) fn sessions_ordered(&self) -> Vec<Session> {
        let mut sessions = self
            .state
            .sessions
            .borrow()
            .values()
            .cloned()
            .collect::<Vec<_>>();
        sessions.sort_by_key(Session::order);
        sessions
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
    pub(crate) fn clock(&self) -> &RefCell<GlobalClock> {
        &self.state.clock
    }

    #[inline]
    pub(crate) fn autostart(&self) -> &RefCell<GlobalAutostart> {
        &self.state.autostart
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

    #[inline]
    pub(crate) fn plugins(&self) -> &RefCell<Plugins> {
        &self.state.plugins
    }
}

impl PartialEq<Global> for Global {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.version == other.version
    }
}
