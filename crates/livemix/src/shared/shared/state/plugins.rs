use super::super::*;

/// One instantiated plugin in a chain.
#[derive(Debug, Clone)]
pub struct Plugin {
    pub(crate) id: PluginId,
    pub(crate) kind: PluginKind,
    pub(crate) insertion: Insertion,
    pub(crate) order: u32,
    pub(crate) enabled: bool,
    settings: BTreeMap<ConfigKey, Value>,
    pub(crate) sidechain: Sidechain,
    pub(crate) output: u8,
    pub(crate) in_chain: bool,
    pub(crate) taps: Vec<PluginTap>,
    pub(crate) levels: Arc<AtomicPluginLevels>,
    pub(crate) meters: Arc<AtomicPluginMeters>,
    pub(crate) spectrum: Arc<AtomicSpectrum>,
}

impl Plugin {
    /// Instantiate a plugin with every parameter at its default.
    pub(crate) fn new(id: PluginId, kind: PluginKind, insertion: Insertion, order: u32) -> Self {
        Self::from_state(
            id,
            kind,
            insertion,
            order,
            true,
            BTreeMap::new(),
            Sidechain::NONE,
            dsp::OUTPUT_MAIN as u8,
            true,
            Vec::new(),
        )
    }

    /// Another plugin exactly like this one, under a new name.
    pub(crate) fn duplicate(&self, id: PluginId) -> Self {
        Self {
            id,
            kind: self.kind,
            insertion: self.insertion,
            order: self.order,
            enabled: self.enabled,
            settings: self.settings.clone(),
            sidechain: self.sidechain,
            output: self.output,
            in_chain: self.in_chain,
            taps: self.taps.clone(),
            levels: AtomicPluginLevels::shared(),
            meters: AtomicPluginMeters::shared(),
            spectrum: AtomicSpectrum::shared(),
        }
    }

    #[allow(clippy::too_many_arguments)]
    /// Rebuild a plugin from what was stored for it.
    pub(crate) fn from_state(
        id: PluginId,
        kind: PluginKind,
        insertion: Insertion,
        order: u32,
        enabled: bool,
        mut settings: BTreeMap<ConfigKey, Value>,
        sidechain: Sidechain,
        output: u8,
        in_chain: bool,
        mut taps: Vec<PluginTap>,
    ) -> Self {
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

        let output = if descriptor.has_output(output as usize) {
            output
        } else {
            dsp::OUTPUT_MAIN as u8
        };

        Self {
            id,
            kind,
            insertion,
            order,
            enabled,
            settings,
            sidechain,
            output,
            in_chain,
            taps,
            levels: AtomicPluginLevels::shared(),
            meters: AtomicPluginMeters::shared(),
            spectrum: AtomicSpectrum::shared(),
        }
    }

    /// Every setting stored for this plugin.
    #[inline]
    pub(crate) fn settings(&self) -> impl Iterator<Item = (&ConfigKey, &Value)> {
        self.settings.iter()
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

/// A lock-free meter level for a single target, one per channel.
#[derive(Debug)]
pub struct AtomicPluginMeters {
    outputs: [AtomicMeter; dsp::MAX_OUTPUTS],
}

impl AtomicPluginMeters {
    /// A fresh set, all silent.
    #[inline]
    pub(crate) fn shared() -> Arc<Self> {
        Arc::new(Self {
            outputs: std::array::from_fn(|_| AtomicMeter {
                bits: AtomicU64::new(AtomicMeter::pack(MeterLevels::default())),
                midi: AtomicU32::new(0f32.to_bits()),
            }),
        })
    }

    /// The level one output is producing.
    #[inline]
    pub(crate) fn load(&self, output: usize) -> MeterLevels {
        match self.outputs.get(output) {
            Some(meter) => meter.load(),
            None => MeterLevels::default(),
        }
    }

    /// Store the latest level for one output.
    #[inline]
    pub(crate) fn store(&self, output: usize, levels: MeterLevels) {
        if let Some(meter) = self.outputs.get(output) {
            meter.store(levels);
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
    pub(crate) fn plugin_out_views(&self) -> &Mutex<HashMap<(usize, u32), (ChainHost, PluginId)>> {
        &self.inner.plugin_out_views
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

        match transfer {
            api::Transfer::Move if from == to => {
                let changed = {
                    let mut plugins = self.inner.plugins.lock();

                    let Some(chain) = plugins.get_mut(&from) else {
                        return;
                    };

                    api::place_plugin(chain, plugin_id, insertion, position)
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

                    plugin.sidechain = keyable(to, plugin.sidechain);
                    plugin.taps.retain(|tap| tappable(to, *tap));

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
                    copy.sidechain = keyable(to, copy.sidechain);
                    copy.taps.retain(|tap| tappable(to, *tap));

                    let destination = plugins.entry(to).or_default();
                    let order = api::attach_plugin(destination, copy, insertion, position);

                    (order as usize) + 1 < destination.len()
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

    /// Key a plugin's detector off another port, or off its own input again.
    pub(crate) fn set_plugin_sidechain(
        &self,
        host: ChainHost,
        plugin_id: PluginId,
        sidechain: Sidechain,
    ) {
        let sidechain = keyable(host, sidechain);

        {
            let mut plugins = self.inner.plugins.lock();

            let Some(plugin) = plugins
                .get_mut(&host)
                .and_then(|c| c.iter_mut().find(|p| p.id == plugin_id))
            else {
                return;
            };

            if dsp::descriptor(plugin.kind).inputs.len() <= dsp::INPUT_SIDECHAIN {
                return;
            }

            if plugin.sidechain == sidechain {
                return;
            }

            plugin.sidechain = sidechain;
        }

        self.notify(ClientEvent::PluginsChanged(host));
    }

    /// Choose which of a plugin's outputs carries on down the chain it sits in.
    pub(crate) fn set_plugin_output(&self, host: ChainHost, plugin_id: PluginId, output: u8) {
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

            if plugin.output == output {
                return;
            }

            plugin.output = output;
        }

        self.notify(ClientEvent::PluginsChanged(host));
    }

    /// Say whether the chain carries on with what one plugin produced.
    pub(crate) fn set_plugin_in_chain(&self, host: ChainHost, plugin_id: PluginId, in_chain: bool) {
        {
            let mut plugins = self.inner.plugins.lock();

            let Some(plugin) = plugins
                .get_mut(&host)
                .and_then(|c| c.iter_mut().find(|p| p.id == plugin_id))
            else {
                return;
            };

            if plugin.in_chain == in_chain {
                return;
            }

            plugin.in_chain = in_chain;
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
        port: PortId,
        channels: ChannelMap,
    ) {
        let tap = PluginTap::new(output, port, channels);

        if !tap.is_routed() || !tappable(host, tap) {
            return;
        }

        if self.inner.ports.lock().get(&port).map(|p| p.direction) != Some(Direction::Output) {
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

            match plugin
                .taps
                .iter_mut()
                .find(|t| t.output == output && t.port == port)
            {
                Some(existing) => {
                    if existing.channels == channels {
                        return;
                    }

                    existing.channels = channels;
                }
                None => plugin.taps.push(tap),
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
    pub(crate) fn set_plugin_out_view(
        &self,
        client_id: usize,
        view_id: u32,
        host: ChainHost,
        plugin_id: PluginId,
    ) {
        {
            let mut views = self.inner.plugin_out_views.lock();

            if views.insert((client_id, view_id), (host, plugin_id)) == Some((host, plugin_id)) {
                return;
            }
        }

        self.notify(ClientEvent::PluginOutViewChanged {
            client_id,
            view_id,
            host,
            plugin_id,
        });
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
