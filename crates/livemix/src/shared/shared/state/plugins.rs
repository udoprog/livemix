use super::super::*;

use crate::plugins::{Prepared, Staged};

/// One instantiated plugin in a chain.
#[derive(Debug, Clone)]
pub struct Plugin {
    pub(crate) id: PluginId,
    pub(crate) kind: PluginKind,
    /// What the user calls this one, or empty where nothing has been typed and
    /// the kind's own tag stands in.
    pub(crate) name: String,
    pub(crate) insertion: Insertion,
    pub(crate) order: u32,
    pub(crate) enabled: bool,
    pub(crate) width: PluginWidth,
    settings: BTreeMap<ConfigKey, Value>,
    pub(crate) keys: Vec<PluginKey>,
    pub(crate) ports: ChainPorts,
    pub(crate) taps: Vec<PluginTap>,
    pub(crate) levels: Arc<AtomicPluginLevels>,
    pub(crate) meters: Arc<AtomicPluginMeters>,
    pub(crate) spectrum: Arc<AtomicSpectrum>,
    /// What the control plane has built ahead of the audio thread for this
    /// plugin. See [`SharedState::stage_chain`].
    pub(crate) staged: Arc<Staged>,
    /// Where this plugin stood the last time its chain was staged.
    placed: Option<Placement>,
}

/// Where a plugin stands, as far as whether the audio thread needs a new
/// instance of it goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Placement {
    host: ChainHost,
    post: bool,
    enabled: bool,
}

impl Placement {
    /// Whether going from `self` to `now` asks the audio thread for a plugin
    /// it does not hold: one in another chain, or a bypassed one engaged again,
    /// which starts from silence.
    fn wants_fresh(self, now: Placement) -> bool {
        self.host != now.host || self.post != now.post || (!self.enabled && now.enabled)
    }
}

/// Everything a stored plugin is apart from its identity, which is what
/// [`Plugin::from_state`] is handed rather than eleven arguments in a row.
pub(crate) struct StoredPlugin {
    pub(crate) name: String,
    pub(crate) insertion: Insertion,
    pub(crate) order: u32,
    pub(crate) enabled: bool,
    pub(crate) width: PluginWidth,
    pub(crate) settings: BTreeMap<ConfigKey, Value>,
    pub(crate) keys: Vec<PluginKey>,
    pub(crate) ports: ChainPorts,
    pub(crate) taps: Vec<PluginTap>,
}

impl StoredPlugin {
    /// A plugin nothing has been stored for: engaged, unnamed, as wide as the
    /// strip, and standing in the chain the way every plugin does until somebody
    /// says otherwise.
    pub(crate) fn new(insertion: Insertion, order: u32) -> Self {
        Self {
            name: String::new(),
            insertion,
            order,
            enabled: true,
            width: PluginWidth::FOLLOW,
            settings: BTreeMap::new(),
            keys: Vec::new(),
            ports: ChainPorts::DEFAULT,
            taps: Vec::new(),
        }
    }
}

impl Plugin {
    /// Instantiate a plugin with every parameter at its default.
    pub(crate) fn new(id: PluginId, kind: PluginKind, insertion: Insertion, order: u32) -> Self {
        Self::from_state(id, kind, StoredPlugin::new(insertion, order))
    }

    /// Another plugin exactly like this one, under a new identity.
    pub(crate) fn duplicate(&self, id: PluginId) -> Self {
        Self {
            id,
            kind: self.kind,
            name: self.name.clone(),
            insertion: self.insertion,
            order: self.order,
            enabled: self.enabled,
            width: self.width,
            settings: self.settings.clone(),
            keys: self.keys.clone(),
            ports: self.ports,
            taps: self.taps.clone(),
            levels: AtomicPluginLevels::shared(),
            meters: AtomicPluginMeters::shared(),
            spectrum: AtomicSpectrum::shared(),
            staged: Staged::shared(),
            placed: None,
        }
    }

    /// Rebuild a plugin from what was stored for it.
    pub(crate) fn from_state(id: PluginId, kind: PluginKind, stored: StoredPlugin) -> Self {
        let StoredPlugin {
            name,
            insertion,
            order,
            enabled,
            width,
            mut settings,
            mut keys,
            ports,
            mut taps,
        } = stored;

        let descriptor = dsp::descriptor(kind);
        for param in descriptor.params {
            let Ok(key) = param.key.parse::<ConfigKey>() else {
                debug_assert!(
                    false,
                    "descriptor parameter key {:?} must be valid",
                    param.key
                );
                continue;
            };
            settings
                .entry(key)
                .or_insert_with(|| param.encoded_default());
        }

        settings.retain(|key, _| descriptor.params.iter().any(|param| key.matches(param.key)));

        taps.retain(|tap| descriptor.has_output(tap.output as usize));
        keys.retain(|key| key.is_keyed() && (key.input as usize) < descriptor.inputs.len());

        let ports = ports.trim(descriptor.inputs.len(), descriptor.outputs.len());

        Self {
            id,
            kind,
            name,
            insertion,
            order,
            enabled,
            width,
            settings,
            keys,
            ports,
            taps,
            levels: AtomicPluginLevels::shared(),
            meters: AtomicPluginMeters::shared(),
            spectrum: AtomicSpectrum::shared(),
            staged: Staged::shared(),
            placed: None,
        }
    }

    /// Every setting stored for this plugin.
    #[inline]
    pub(crate) fn settings(&self) -> impl Iterator<Item = (&ConfigKey, &Value)> {
        self.settings.iter()
    }

    /// Every setting stored for this plugin, as stored.
    #[inline]
    pub(crate) fn settings_map(&self) -> &BTreeMap<ConfigKey, Value> {
        &self.settings
    }

    /// One setting as it now stands, or nothing where it has never been written.
    #[inline]
    pub(crate) fn setting(&self, key: &ConfigKey) -> Option<&Value> {
        self.settings.get(key)
    }

    /// Set one setting, returning whether it changed anything.
    pub(crate) fn set_setting(&mut self, key: &ConfigKey, value: &Value) -> bool {
        let descriptor = dsp::descriptor(self.kind);

        let Some(index) = descriptor
            .params
            .iter()
            .position(|param| key.matches(param.key))
        else {
            return false;
        };

        let Some(param) = descriptor.param(index) else {
            return false;
        };

        let decoded = param.decode(value);
        let stored = param.encode(decoded);

        if self.settings.get(key) == Some(&stored) {
            return false;
        }

        self.settings.insert(*key, stored);
        true
    }
}

/// **What one rendered view is drawing of one plugin**: its ports, which every
/// such view reads, and its live plot where `levels` says so.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PluginView {
    pub(crate) host: ChainHost,
    pub(crate) plugin_id: PluginId,
    pub(crate) levels: bool,
}

/// What one plugin is doing, for its meters and its transfer curve.
#[derive(Debug)]
pub struct AtomicPluginLevels {
    bits: AtomicU64,
}

impl AtomicPluginLevels {
    /// Create a new cell, at silence.
    #[inline]
    pub(crate) fn shared() -> Arc<Self> {
        Arc::new(Self {
            bits: AtomicU64::new(Self::pack(
                dsp::SILENCE_DB,
                dsp::SILENCE_DB,
                dsp::SILENCE_DB,
                dsp::SILENCE_DB,
            )),
        })
    }

    /// One decibel figure as hundredths, saturating rather than wrapping: a
    /// level past the end of the scale is pinned to it, never folded to the
    /// other end of the meter.
    #[inline]
    fn to_centi(db: f32) -> i64 {
        let centi = (db * 100.0).round();

        if !centi.is_finite() {
            return i64::from(i16::MIN);
        }

        (centi as i64).clamp(i64::from(i16::MIN), i64::from(i16::MAX))
    }

    #[inline]
    fn from_centi(bits: u64, slot: u32) -> f32 {
        f32::from((bits >> (slot * 16)) as u16 as i16) / 100.0
    }

    #[inline]
    fn pack(input: f32, output: f32, detector: f32, curve_out: f32) -> u64 {
        let field = |db: f32, slot: u32| ((Self::to_centi(db) as i16) as u16 as u64) << (slot * 16);

        field(input, 0) | field(output, 1) | field(detector, 2) | field(curve_out, 3)
    }

    /// Put the reading back at silence.
    #[inline]
    pub(crate) fn clear(&self) {
        self.store(
            dsp::SILENCE_DB,
            dsp::SILENCE_DB,
            dsp::SILENCE_DB,
            dsp::SILENCE_DB,
        );
    }

    /// Store the latest reading, in dBFS.
    #[inline]
    pub(crate) fn store(&self, input: f32, output: f32, detector: f32, curve_out: f32) {
        self.bits.store(
            Self::pack(input, output, detector, curve_out),
            Ordering::Relaxed,
        );
    }

    /// Load the latest reading.
    #[inline]
    pub(crate) fn load(&self) -> api::PluginLevels {
        let bits = self.bits.load(Ordering::Relaxed);

        let detector = Self::from_centi(bits, 2);
        let curve_out = Self::from_centi(bits, 3);

        api::PluginLevels {
            input: Self::from_centi(bits, 0),
            output: Self::from_centi(bits, 1),
            detector,
            reduction: curve_out - detector,
        }
    }
}

/// A lock-free meter level per port of one plugin, one reading per channel.
/// Both sides: a port is a port, and an input reading nothing is the fastest way
/// to see that a key was never wired.
#[derive(Debug)]
pub struct AtomicPluginMeters {
    inputs: [AtomicMeter; dsp::MAX_INPUTS],
    outputs: [AtomicMeter; dsp::MAX_OUTPUTS],
}

impl AtomicPluginMeters {
    /// A fresh set, all silent.
    #[inline]
    pub(crate) fn shared() -> Arc<Self> {
        Arc::new(Self {
            inputs: std::array::from_fn(|_| AtomicMeter::silent()),
            outputs: std::array::from_fn(|_| AtomicMeter::silent()),
        })
    }

    /// The level one port on one side is carrying.
    #[inline]
    pub(crate) fn load(&self, side: Direction, index: usize) -> MeterLevels {
        match self.side(side).get(index) {
            Some(meter) => meter.load(),
            None => MeterLevels::default(),
        }
    }

    /// Store the latest level for one port.
    #[inline]
    pub(crate) fn store(&self, side: Direction, index: usize, levels: MeterLevels) {
        if let Some(meter) = self.side(side).get(index) {
            meter.store(levels);
        }
    }

    #[inline]
    fn side(&self, side: Direction) -> &[AtomicMeter] {
        match side {
            Direction::Input => &self.inputs,
            Direction::Output => &self.outputs,
        }
    }
}

impl<'a> SharedState<'a> {
    /// Get the plugin chains, keyed by what they are attached to.
    #[inline]
    pub(crate) fn plugins(&self) -> &Mutex<HashMap<ChainHost, Vec<Plugin>>> {
        &self.inner.plugins
    }

    /// Live analyzer requirements, keyed by the browser client and rendered
    /// view that owns them.
    #[inline]
    pub(crate) fn analyzer_views(&self) -> &Mutex<HashMap<(usize, u32), AnalyzerView>> {
        &self.inner.analyzer_views
    }

    /// Live plugin-output requirements, keyed the same way: which plugin's
    /// outputs each rendered view is reading.
    #[inline]
    pub(crate) fn plugin_out_views(&self) -> &Mutex<HashMap<(usize, u32), PluginView>> {
        &self.inner.plugin_out_views
    }

    /// **Build ahead of the audio thread whatever it is about to need for
    /// `host`'s chain**: a plugin for each one it does not hold yet, and a
    /// silent one to take the memory of each it is about to re-enable. Built
    /// outside the plugins lock, which the audio thread also takes, and before
    /// the change is notified, so that it is there when the chain is adopted.
    /// Whatever is not ready in time the audio thread builds itself.
    pub(crate) fn stage_chain(&self, host: ChainHost) {
        let rate = self.graph_rate();

        if rate == 0 {
            return;
        }

        let wanted = {
            let mut plugins = self.inner.plugins.lock();

            let Some(chain) = plugins.get_mut(&host) else {
                return;
            };

            let mut wanted = Vec::new();

            for plugin in chain.iter_mut() {
                let now = Placement {
                    host,
                    post: plugin.insertion.is_post_fader(),
                    enabled: plugin.enabled,
                };

                let fresh = plugin.placed.is_none_or(|was| was.wants_fresh(now));
                plugin.placed = Some(now);

                if fresh {
                    wanted.push((
                        plugin.staged.clone(),
                        plugin.kind,
                        plugin.settings.clone(),
                        plugin.keys.clone(),
                        plugin.taps.clone(),
                    ));
                }
            }

            wanted
        };

        if wanted.is_empty() {
            return;
        }

        crate::plugins::start_retiring();

        let ctx = crate::plugins::Ctx {
            rate: rate as f32,
            frames: self.graph_quantum() as usize,
        };

        for (staged, kind, settings, keys, taps) in wanted {
            staged.put(Prepared::new(kind, settings, keys, taps, &ctx));
        }
    }

    /// Drop a host's plugin chain, mirroring the database's cascade.
    pub(crate) fn drop_chain(&self, host: ChainHost) {
        self.inner.plugins.lock().remove(&host);
    }

    /// Whether the port or bus a chain would hang off actually exists.
    fn host_exists(&self, host: ChainHost) -> bool {
        match host {
            ChainHost::Port { id } => self.inner.ports.lock().contains_key(&id),
            ChainHost::Bus { id } => self.inner.buses.lock().contains_key(&id),
        }
    }

    /// Instantiate a plugin in one of the visible gaps of a host's chain.
    pub(crate) fn add_plugin(
        &self,
        host: ChainHost,
        kind: PluginKind,
        insertion: Insertion,
        position: u32,
    ) {
        if !self.host_exists(host) {
            return;
        }

        let plugin_id = PluginId::random();

        let renumbered = {
            let mut plugins = self.inner.plugins.lock();
            let chain = plugins.entry(host).or_default();

            let plugin = Plugin::new(plugin_id, kind, insertion, 0);
            let order = api::attach_plugin(chain, plugin, insertion, position);

            (order as usize) + 1 < chain.len()
        };

        self.notify_created(ClientEvent::PluginAdded(host, plugin_id));

        if renumbered {
            self.notify(ClientEvent::PluginsChanged(host));
        }
    }

    /// Remove a plugin, and with it everything stored for it.
    pub(crate) fn remove_plugin(&self, host: ChainHost, plugin_id: PluginId) {
        {
            let mut plugins = self.inner.plugins.lock();

            let Some(chain) = plugins.get_mut(&host) else {
                return;
            };

            let Some(position) = chain.iter().position(|p| p.id == plugin_id) else {
                return;
            };

            chain.remove(position);
            api::renumber_chain(chain);
            prune_feeds(chain);
        }

        self.notify(ClientEvent::PluginRemoved(host, plugin_id));
        self.notify(ClientEvent::PluginsChanged(host));
    }

    /// Place a plugin in an exact visible gap: across the fader, across hosts,
    /// or copied into either.
    pub(crate) fn place_plugin(
        &self,
        from: ChainHost,
        plugin_id: PluginId,
        to: ChainHost,
        insertion: Insertion,
        position: u32,
        transfer: api::Transfer,
    ) {
        if !self.host_exists(to) {
            return;
        }

        let insertion = insertion.to_chain();

        // Read before the plugins lock, which is the order the tree keeps.
        let landing = match to {
            ChainHost::Port { id } => self.inner.ports.lock().get(&id).map(|p| p.direction),
            ChainHost::Bus { .. } => None,
        };

        match transfer {
            api::Transfer::Move if from == to => {
                let changed = {
                    let mut plugins = self.inner.plugins.lock();

                    let Some(chain) = plugins.get_mut(&from) else {
                        return;
                    };

                    let placed = api::place_plugin(chain, plugin_id, insertion, position);
                    placed | prune_feeds(chain)
                };

                if changed {
                    self.notify(ClientEvent::PluginsChanged(from));
                }
            }
            api::Transfer::Move => {
                {
                    let mut plugins = self.inner.plugins.lock();

                    let Some(source) = plugins.get_mut(&from) else {
                        return;
                    };

                    let Some(mut plugin) = api::detach_plugin(source, plugin_id) else {
                        return;
                    };

                    prune_feeds(source);

                    plugin.keys.retain(|key| carried(from, to, *key));
                    plugin.taps.retain(|tap| tappable(to, *tap, landing));

                    let destination = plugins.entry(to).or_default();
                    api::attach_plugin(destination, plugin, insertion, position);
                }

                self.notify(ClientEvent::PluginRemoved(from, plugin_id));
                self.notify(ClientEvent::PluginsChanged(from));
                self.notify(ClientEvent::PluginsChanged(to));
            }
            api::Transfer::Copy => {
                let copy_id = PluginId::random();

                let renumbered = {
                    let mut plugins = self.inner.plugins.lock();

                    let Some(original) = plugins
                        .get(&from)
                        .and_then(|chain| chain.iter().find(|p| p.id == plugin_id))
                    else {
                        return;
                    };

                    let mut copy = original.duplicate(copy_id);
                    copy.keys.retain(|key| carried(from, to, *key));
                    copy.taps.retain(|tap| tappable(to, *tap, landing));

                    let destination = plugins.entry(to).or_default();
                    let order = api::attach_plugin(destination, copy, insertion, position);
                    let pruned = prune_feeds(destination);

                    (order as usize) + 1 < destination.len() || pruned
                };

                self.notify_created(ClientEvent::PluginAdded(to, copy_id));

                if renumbered {
                    self.notify(ClientEvent::PluginsChanged(to));
                }
            }
        }
    }

    /// Bypass or engage a plugin, leaving it in its chain either way.
    pub(crate) fn set_plugin_enabled(&self, host: ChainHost, plugin_id: PluginId, enabled: bool) {
        {
            let mut plugins = self.inner.plugins.lock();

            let Some(plugin) = plugins
                .get_mut(&host)
                .and_then(|c| c.iter_mut().find(|p| p.id == plugin_id))
            else {
                return;
            };

            if plugin.enabled == enabled {
                return;
            }

            plugin.enabled = enabled;
        }

        self.notify(ClientEvent::PluginsChanged(host));
    }

    /// **Read one of a plugin's inputs off another port, or off the chain
    /// again.** Keying an input takes it off the chain in the same move, since
    /// the chain wins wherever it is joined and a key that changed nothing would
    /// be a switch thrown twice for one decision.
    ///
    /// **A key off another plugin is taken only from one earlier in the same
    /// chain**, which is the one that has run by the time this one does; any
    /// other is a feedback path or a block from a cycle ago, and is refused, as
    /// is an output the source does not declare. See [`feed_holds`].
    pub(crate) fn set_plugin_key(&self, host: ChainHost, plugin_id: PluginId, key: PluginKey) {
        let key = PluginKey::with_source(key.input, keyable(host, key.source()));

        {
            let mut plugins = self.inner.plugins.lock();

            let Some(chain) = plugins.get_mut(&host) else {
                return;
            };

            if let Some(source) = key.source_plugin()
                && !feed_holds(chain, plugin_id, key)
            {
                tracing::warn!(
                    ?host,
                    ?plugin_id,
                    ?source,
                    output = ?key.output,
                    "Refusing a key off a plugin that does not run before it or lacks that output"
                );
                return;
            }

            let Some(plugin) = chain.iter_mut().find(|p| p.id == plugin_id) else {
                return;
            };

            if usize::from(key.input) >= dsp::descriptor(plugin.kind).inputs.len() {
                return;
            }

            let standing = plugin.keys.iter().position(|k| k.input == key.input);

            let joined = !key.is_keyed();

            let ports = plugin
                .ports
                .join(Direction::Input, usize::from(key.input), joined);

            let moved = plugin.ports != ports;
            plugin.ports = ports;

            match (standing, key.is_keyed()) {
                (Some(index), true) if plugin.keys[index] == key && !moved => return,
                (Some(index), true) => plugin.keys[index] = key,
                (Some(index), false) => {
                    plugin.keys.remove(index);
                }
                (None, true) => plugin.keys.push(key),
                (None, false) if !moved => return,
                (None, false) => {}
            }
        }

        self.notify(ClientEvent::PluginsChanged(host));
    }

    /// Join one of a plugin's own ports to the chain it stands in, or take it
    /// off.
    #[inline]
    pub(crate) fn set_plugin_chain_port(
        &self,
        host: ChainHost,
        plugin_id: PluginId,
        side: Direction,
        index: u8,
        joined: bool,
    ) {
        self.write_chain_port(host, plugin_id, side, index, Some(joined), None);
    }

    /// **Wire the chain to one of a plugin's own ports, channel by channel.**
    /// The chain is an end like any other, so the map runs between the strip's
    /// width and the plugin's -- into the plugin on an input, out of it on an
    /// output.
    #[inline]
    pub(crate) fn set_plugin_chain_channels(
        &self,
        host: ChainHost,
        plugin_id: PluginId,
        side: Direction,
        index: u8,
        channels: ChannelMap,
    ) {
        self.write_chain_port(host, plugin_id, side, index, None, Some(channels));
    }

    /// **The chain's crossing with one of a plugin's own ports, made or broken.**
    /// Whether the chain runs through a port and which channels it crosses on
    /// are one fact from the matrix's side, so pressing the last crossing off
    /// takes the port off the chain and pressing one back on puts it there --
    /// the same move a tap makes when its map empties.
    #[inline]
    pub(crate) fn set_plugin_chain_crossing(
        &self,
        host: ChainHost,
        plugin_id: PluginId,
        side: Direction,
        index: u8,
        joined: bool,
        channels: ChannelMap,
    ) {
        self.write_chain_port(host, plugin_id, side, index, Some(joined), Some(channels));
    }

    /// One write for one port: whichever of the two things about it is being
    /// said, so that saying both is one notification rather than two.
    fn write_chain_port(
        &self,
        host: ChainHost,
        plugin_id: PluginId,
        side: Direction,
        index: u8,
        joined: Option<bool>,
        channels: Option<ChannelMap>,
    ) {
        {
            let mut plugins = self.inner.plugins.lock();

            let Some(plugin) = plugins
                .get_mut(&host)
                .and_then(|c| c.iter_mut().find(|p| p.id == plugin_id))
            else {
                return;
            };

            let descriptor = dsp::descriptor(plugin.kind);

            let declared = match side {
                Direction::Input => descriptor.inputs.len(),
                Direction::Output => descriptor.outputs.len(),
            };

            if usize::from(index) >= declared {
                return;
            }

            let mut ports = plugin.ports;

            if let Some(joined) = joined {
                ports = ports.join(side, usize::from(index), joined);
            }

            if let Some(channels) = channels {
                ports = ports.with_channels(side, usize::from(index), channels);
            }

            if plugin.ports == ports {
                return;
            }

            plugin.ports = ports;
        }

        self.notify(ClientEvent::PluginsChanged(host));
    }

    /// Run a plugin at a width of its own, or at the strip's again.
    pub(crate) fn set_plugin_width(
        &self,
        host: ChainHost,
        plugin_id: PluginId,
        width: PluginWidth,
    ) {
        {
            let mut plugins = self.inner.plugins.lock();

            let Some(plugin) = plugins
                .get_mut(&host)
                .and_then(|c| c.iter_mut().find(|p| p.id == plugin_id))
            else {
                return;
            };

            if plugin.width == width {
                return;
            }

            plugin.width = width;
        }

        self.notify(ClientEvent::PluginsChanged(host));
    }

    /// Call a plugin something, or take the name off again.
    pub(crate) fn set_plugin_name(&self, host: ChainHost, plugin_id: PluginId, name: &str) {
        let name = name.trim();

        {
            let mut plugins = self.inner.plugins.lock();

            let Some(plugin) = plugins
                .get_mut(&host)
                .and_then(|c| c.iter_mut().find(|p| p.id == plugin_id))
            else {
                return;
            };

            if plugin.name == name {
                return;
            }

            plugin.name.clear();
            plugin.name.push_str(name);
        }

        self.notify(ClientEvent::PluginsChanged(host));
    }

    /// Deliver one of a plugin's outputs to an output port, or stop delivering
    /// it.
    pub(crate) fn set_plugin_tap(
        &self,
        host: ChainHost,
        plugin_id: PluginId,
        output: u8,
        to: TapTarget,
        channels: ChannelMap,
    ) {
        let tap = PluginTap::new(output, to, channels);

        // Both readings come off the ports lock before the plugins lock is
        // taken, which is the order the tree keeps.
        let (hosted_on, exists) = {
            let ports = self.inner.ports.lock();

            let hosted_on = match host {
                ChainHost::Port { id } => ports.get(&id).map(|p| p.direction),
                ChainHost::Bus { .. } => None,
            };

            let exists = match to {
                TapTarget::Port { id } => {
                    ports.get(&id).map(|p| p.direction) == Some(Direction::Output)
                }
                TapTarget::Bus { id } => self.inner.buses.lock().contains_key(&id),
            };

            (hosted_on, exists)
        };

        if !tap.is_routed() || !tappable(host, tap, hosted_on) || !exists {
            return;
        }

        {
            let mut plugins = self.inner.plugins.lock();

            let Some(plugin) = plugins
                .get_mut(&host)
                .and_then(|c| c.iter_mut().find(|p| p.id == plugin_id))
            else {
                return;
            };

            if !dsp::descriptor(plugin.kind).has_output(output as usize) {
                return;
            }

            let standing = plugin
                .taps
                .iter()
                .position(|t| t.output == output && t.to == to);

            match (standing, channels.is_silent()) {
                (Some(index), true) => {
                    plugin.taps.remove(index);
                }
                (Some(index), false) => {
                    let Some(existing) = plugin.taps.get_mut(index) else {
                        return;
                    };

                    if existing.channels == channels {
                        return;
                    }

                    existing.channels = channels;
                }
                (None, true) => return,
                (None, false) => plugin.taps.push(tap),
            }
        }

        self.notify(ClientEvent::PluginsChanged(host));
    }

    /// Set one of a plugin's settings.
    pub(crate) fn set_plugin_setting(
        &self,
        host: ChainHost,
        plugin_id: PluginId,
        key: &str,
        value: &Value,
    ) {
        let (key, value) = {
            let Ok(key) = key.parse::<crate::plugins::ConfigKey>() else {
                return;
            };
            let mut plugins = self.inner.plugins.lock();

            let Some(plugin) = plugins
                .get_mut(&host)
                .and_then(|c| c.iter_mut().find(|p| p.id == plugin_id))
            else {
                return;
            };

            if !plugin.set_setting(&key, value) {
                return;
            }
            let value = plugin
                .settings
                .get(&key)
                .cloned()
                .unwrap_or_else(|| value.clone());
            (key, value)
        };

        self.notify(ClientEvent::PluginSettingChanged {
            host,
            plugin_id,
            key,
            value,
        });
    }

    /// Set one normalized requirement for a rendered analyzer.
    pub(crate) fn set_analyzer_setting(
        &self,
        client_id: usize,
        view_id: u32,
        target: Option<SampleTarget>,
        insertion: Insertion,
        key: &str,
        value: &Value,
    ) {
        let Ok(key) = key.parse::<ConfigKey>() else {
            return;
        };
        let Some(value) = crate::spectrum::normalize_setting(&key, value) else {
            return;
        };

        {
            let mut views = self.inner.analyzer_views.lock();
            let view = views.entry((client_id, view_id)).or_default();

            if view.target == target
                && view.insertion == insertion
                && view.settings.get(&key) == Some(&value)
            {
                return;
            }

            view.target = target;
            view.insertion = insertion;
            view.settings.insert(key, value.clone());
        }

        self.notify(ClientEvent::AnalyzerSettingChanged {
            client_id,
            view_id,
            target,
            insertion,
            key,
            value,
        });
    }

    /// Stop considering one rendered analyzer's requirements.
    pub(crate) fn remove_analyzer_view(&self, client_id: usize, view_id: u32) {
        if self
            .inner
            .analyzer_views
            .lock()
            .remove(&(client_id, view_id))
            .is_none()
        {
            return;
        }

        self.notify(ClientEvent::AnalyzerViewRemoved { client_id, view_id });
    }

    /// Say which plugin one rendered view is reading the outputs of.
    pub(crate) fn set_plugin_out_view(&self, client_id: usize, view_id: u32, view: PluginView) {
        {
            let mut views = self.inner.plugin_out_views.lock();

            if views.insert((client_id, view_id), view) == Some(view) {
                return;
            }
        }

        self.notify(ClientEvent::PluginOutViewChanged {
            client_id,
            view_id,
            view,
        });
    }

    /// **Every plugin some view is drawing the live plot of**, into `out`.
    /// Nothing else is worth a reading.
    pub(crate) fn plotted_plugins(&self, out: &mut Vec<PluginId>) {
        out.clear();

        for view in self.inner.plugin_out_views.lock().values() {
            if view.levels && !out.contains(&view.plugin_id) {
                out.push(view.plugin_id);
            }
        }
    }

    /// Stop rendering outputs for one view's sake.
    pub(crate) fn remove_plugin_out_view(&self, client_id: usize, view_id: u32) {
        if self
            .inner
            .plugin_out_views
            .lock()
            .remove(&(client_id, view_id))
            .is_none()
        {
            return;
        }

        self.notify(ClientEvent::PluginOutViewRemoved { client_id, view_id });
    }
}

/// **Whether a key survives its plugin moving from `from` to `to`.** A key off
/// a strip does wherever the strip may still be keyed from; a key off another
/// plugin names one in the chain it came from, so it stays only in that chain.
fn carried(from: ChainHost, to: ChainHost, key: PluginKey) -> bool {
    match key.source_plugin() {
        Some(..) => from == to,
        None => keyable(to, key.source()).is_keyed(),
    }
}

/// Whether a key off another plugin can be heard where it stands. See
/// [`api::feed_holds`].
pub(crate) fn feed_holds(chain: &[Plugin], listener: PluginId, key: PluginKey) -> bool {
    api::feed_holds(chain, listener, key.source(), |plugin| {
        dsp::descriptor(plugin.kind).outputs.len()
    })
}

/// **Drop every key in `chain` that no longer holds** after a reorder, a
/// removal or a move, handing the input it read back to the chain the way
/// unkeying it does. The caller's `PluginsChanged` is the route event. Whether
/// anything was dropped.
pub(crate) fn prune_feeds(chain: &mut [Plugin]) -> bool {
    let stale = chain
        .iter()
        .flat_map(|plugin| {
            plugin
                .keys
                .iter()
                .filter(|key| !feed_holds(chain, plugin.id, **key))
                .map(move |key| (plugin.id, key.input))
        })
        .collect::<Vec<_>>();

    for &(id, input) in &stale {
        let Some(plugin) = chain.iter_mut().find(|plugin| plugin.id == id) else {
            continue;
        };

        tracing::info!(plugin = ?id, input, "Dropping a key off a plugin that no longer runs before it");

        plugin.keys.retain(|key| key.input != input);
        plugin.ports = plugin
            .ports
            .join(Direction::Input, usize::from(input), true);
    }

    !stale.is_empty()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use api::{ChainHost, Insertion, PluginId, PluginKind, Transfer};

    use crate::config::Config;
    use crate::shared::{Shared, SharedState};

    fn desk() -> Shared {
        Shared::from_config(
            &Config::default_desk(),
            Arc::new(crate::storage::Memory::new()),
        )
        .unwrap()
    }

    fn host(state: &SharedState<'_>) -> ChainHost {
        ChainHost::Port {
            id: *state.ports().lock().keys().next().unwrap(),
        }
    }

    /// Which of `host`'s plugins have something staged, emptying each.
    fn staged(state: &SharedState<'_>, host: ChainHost) -> Vec<(PluginId, bool)> {
        state.plugins().lock()[&host]
            .iter()
            .map(|plugin| (plugin.id, plugin.staged.take().is_some()))
            .collect()
    }

    #[test]
    fn staging_builds_what_the_audio_thread_is_about_to_need() {
        let shared = desk();
        let state = shared.shared();
        state.set_graph_rate(48_000);
        let host = host(&state);

        state.add_plugin(host, PluginKind::Delay, Insertion::PreFader, 0);
        let delay = state.plugins().lock()[&host][0].id;
        assert_eq!(staged(&state, host), [(delay, true)], "a new plugin");

        state.add_plugin(host, PluginKind::Eq, Insertion::PreFader, 1);
        let eq = state.plugins().lock()[&host][1].id;
        assert_eq!(
            staged(&state, host),
            [(delay, false), (eq, true)],
            "only the new one of two"
        );

        state.set_plugin_enabled(host, delay, false);
        assert_eq!(
            staged(&state, host),
            [(delay, false), (eq, false)],
            "bypassing"
        );

        state.set_plugin_enabled(host, delay, true);
        assert_eq!(
            staged(&state, host),
            [(delay, true), (eq, false)],
            "re-enabling"
        );

        state.place_plugin(host, eq, host, Insertion::PreFader, 0, Transfer::Move);
        assert_eq!(
            staged(&state, host),
            [(eq, false), (delay, false)],
            "reordering"
        );

        state.place_plugin(host, delay, host, Insertion::PostFader, 0, Transfer::Move);
        let moved = state.plugins().lock()[&host]
            .iter()
            .map(|plugin| (plugin.id, plugin.staged.take().is_some()))
            .collect::<std::collections::BTreeMap<_, _>>();
        assert_eq!(moved[&delay], true, "across the fader");
        assert_eq!(moved[&eq], false, "left where it was");
    }

    #[test]
    fn nothing_is_staged_before_the_graph_has_a_rate() {
        let shared = desk();
        let state = shared.shared();
        let host = host(&state);

        state.add_plugin(host, PluginKind::Delay, Insertion::PreFader, 0);
        let delay = state.plugins().lock()[&host][0].id;
        assert_eq!(staged(&state, host), [(delay, false)]);
    }
}
