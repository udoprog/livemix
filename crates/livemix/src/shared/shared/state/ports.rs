use super::super::*;

/// Shared access to input and output ports.
pub struct SharedPorts<'a> {
    ports: MutexGuard<'a, HashMap<PortId, Port>>,
}

impl SharedPorts<'_> {
    /// Get a reference to a port.
    pub(crate) fn get(&self, port_id: PortId) -> Option<&Port> {
        self.ports.get(&port_id)
    }
}

/// One output port an input is delivered to directly, with no bus in between.
#[derive(Debug, Clone, Copy, Default)]
pub struct PortOutput {
    pub(crate) channels: ChannelMap,
    pub(crate) insertion: Insertion,
}

/// A lock-free mirror of an input port's polarity.
#[derive(Debug)]
pub struct AtomicPolarity {
    bits: AtomicU32,
}

impl AtomicPolarity {
    /// Create a new shared polarity cell seeded with `polarity`.
    #[inline]
    pub(crate) fn shared(polarity: Polarity) -> Arc<Self> {
        Arc::new(Self {
            bits: AtomicU32::new(polarity.to_bits()),
        })
    }

    /// Store the latest polarity.
    #[inline]
    pub(crate) fn store(&self, polarity: Polarity) {
        self.bits.store(polarity.to_bits(), Ordering::Relaxed);
    }

    /// Load the latest polarity.
    #[inline]
    pub(crate) fn load(&self) -> Polarity {
        Polarity::from_bits(self.bits.load(Ordering::Relaxed))
    }
}

#[derive(Debug, Clone)]
pub struct Port {
    pub(crate) take_player: Option<Arc<crate::tracks::player::Player>>,
    pub(crate) player_revision: u64,
    pub(crate) direction: Direction,
    pub(crate) id: PortId,
    pub(crate) order: u32,
    pub(crate) name: String,
    pub(crate) channel: Channel,
    pub(crate) kind: Kind,
    pub(crate) midi_enabled: bool,
    /// What actually reaches this port, as the mixer last worked it out. Held
    /// here so the surface can be told; nothing on this side decides it.
    pub(crate) carries: Carries,
    pub(crate) style: Style,
    /// The controllers that read this port. **A list, because a port may be
    /// joined to as many as somebody gives it**, and each reads what crosses it
    /// in its own protocol.
    pub(crate) controllers: Vec<api::ControllerId>,
    /// Reconcile owns this entire join row until somebody explicitly writes it.
    /// Persisted so automatic ports remain managed after a restart.
    pub(crate) controller_managed: bool,
    pub(crate) state: State,
    pub(crate) trim: f32,
    /// What an output port trims the finished signal by on its way to the
    /// device, applied after everything else on the strip. Unity on an input
    /// port, which has no device to trim towards.
    pub(crate) output_gain: f32,
    /// Milliseconds an output port holds its signal back on the way to its
    /// device. Nothing on an input port.
    pub(crate) output_delay: u32,
    /// Whether an output port hands its device's latency back upstream, where
    /// it overrides the desk's latency compensation. `None` follows it.
    pub(crate) report_latency: Option<bool>,
    pub(crate) auto_output_delay: bool,
    pub(crate) polarity: Polarity,
    pub(crate) balance: f32,
    pub(crate) analyze: bool,
    pub(crate) meter_taps: MeterTaps,
    pub(crate) monitor: bool,
    /// Whether this strip's rules make links out in the graph. A disconnected
    /// strip keeps its rules, each with its own enabled flag, and makes none of
    /// their links until it is connected again.
    pub(crate) connected: bool,
    /// Whether the strip offers to be disconnected at all. Off, it is always
    /// connected: turning it off connects the strip again.
    pub(crate) disconnectable: bool,
    pub(crate) desktop: bool,
    /// Whether the strip is a virtual device apps can play into or record
    /// from, which it is unless turned off.
    pub(crate) device: bool,
    /// How firmly the strip holds the apps its rules match.
    pub(crate) app_hold: api::AppHold,
    /// The retired flag that said this port *was* the virtual instrument. It is
    /// read once, by
    /// [`SharedState::migrate_virtual_instrument`](crate::shared::SharedState::migrate_virtual_instrument),
    /// and nothing else on the desk asks about it: the instrument is a device
    /// now, and a port is only ever somewhere one is named.
    pub(crate) virtual_instrument: bool,
    pub(crate) width: u32,
    pub(crate) layout: Option<Value>,
    pub(crate) outputs: HashMap<PortId, PortOutput>,
    pub(crate) record: bool,
    pub(crate) control: Arc<AtomicState>,
    pub(crate) trim_control: Arc<AtomicValue>,
    pub(crate) output_gain_control: Arc<AtomicValue>,
    pub(crate) polarity_control: Arc<AtomicPolarity>,
    pub(crate) balance_control: Arc<AtomicValue>,
    pub(crate) meter: Arc<AtomicMeter>,
    /// One reading per tap, published for the taps in `meter_taps`.
    pub(crate) tap_meters: [Arc<AtomicMeter>; Insertion::TAPS],
    pub(crate) arriving: Arc<AtomicMeter>,
    pub(crate) chain_meters: Arc<AtomicChainMeters>,
    pub(crate) spectra: [Arc<AtomicSpectrum>; Insertion::TAPS],
}

impl Port {
    #[inline]
    #[allow(clippy::too_many_arguments)] // one argument per field of the port
    fn new(
        direction: Direction,
        id: PortId,
        order: u32,
        name: String,
        channel: Channel,
        kind: Kind,
        midi_enabled: bool,
        style: Style,
    ) -> Self {
        Self::from_state(
            direction,
            id,
            order,
            name,
            channel,
            kind,
            midi_enabled,
            style,
            State::default(),
            1.0,
            api::DEFAULT_OUTPUT_GAIN,
            Polarity::FLAT,
            0.0,
            false,
            MeterTaps::DEFAULT,
            false,
        )
    }

    #[allow(clippy::too_many_arguments)]
    /// Construct a port from an explicit state, seeding the lock-free control
    /// mirror. Used when building the shared state from persisted config.
    #[inline]
    pub(crate) fn from_state(
        direction: Direction,
        id: PortId,
        order: u32,
        name: String,
        channel: Channel,
        kind: Kind,
        midi_enabled: bool,
        style: Style,
        state: State,
        trim: f32,
        output_gain: f32,
        polarity: Polarity,
        balance: f32,
        analyze: bool,
        meter_taps: MeterTaps,
        monitor: bool,
    ) -> Self {
        Self {
            take_player: None,
            player_revision: 0,
            direction,
            id,
            order,
            name,
            channel,
            kind,
            midi_enabled,
            carries: Carries::configured(kind, midi_enabled),
            style,
            controllers: Vec::new(),
            controller_managed: false,
            analyze,
            meter_taps,
            monitor,
            connected: true,
            disconnectable: false,
            desktop: false,
            device: true,
            app_hold: api::AppHold::Suggest,
            virtual_instrument: false,
            width: api::STRIP_UNITS,
            layout: None,
            outputs: HashMap::new(),
            record: false,
            control: AtomicState::shared(state),
            trim_control: AtomicValue::shared(trim),
            output_gain_control: AtomicValue::shared(output_gain),
            polarity_control: AtomicPolarity::shared(polarity),
            balance_control: AtomicValue::shared(balance),
            meter: AtomicMeter::shared(MeterLevels::default()),
            tap_meters: std::array::from_fn(|_| AtomicMeter::shared(MeterLevels::default())),
            arriving: AtomicMeter::shared(MeterLevels::default()),
            chain_meters: AtomicChainMeters::shared(),
            spectra: std::array::from_fn(|_| AtomicSpectrum::shared()),
            state,
            trim,
            output_gain,
            output_delay: 0,
            report_latency: None,
            auto_output_delay: false,
            polarity,
            balance,
        }
    }

    /// Store one configuration value, reporting whether it changed anything.
    pub(crate) fn set_config(&mut self, key: ConfigKey, value: &Value) -> bool {
        let Some(field) = ConfigField::from_key(&key) else {
            return false;
        };

        match field {
            ConfigField::Name => match value.as_str().map(String::from) {
                Some(name) if name != self.name => {
                    self.name = name;
                    true
                }
                _ => false,
            },
            ConfigField::Channel => match value.decode::<Channel>() {
                Some(channel) if channel != self.channel => {
                    self.channel = channel;
                    true
                }
                _ => false,
            },
            ConfigField::Color | ConfigField::TextColor => self.style.set_config(field, value),
            ConfigField::Desktop => set_flag(&mut self.desktop, value),
            ConfigField::Connected => set_flag(&mut self.connected, value),
            ConfigField::Disconnectable => set_flag(&mut self.disconnectable, value),
            ConfigField::AutoOutputDelay if self.direction == Direction::Output => {
                set_flag(&mut self.auto_output_delay, value)
            }
            ConfigField::Device => set_flag(&mut self.device, value),
            ConfigField::AppHold => match api::AppHold::from_value(value) {
                Some(hold) if hold != self.app_hold => {
                    self.app_hold = hold;
                    true
                }
                _ => false,
            },
            ConfigField::MidiEnabled => set_flag(&mut self.midi_enabled, value),
            ConfigField::Width => set_units(&mut self.width, value),
            ConfigField::StripLayout => set_layout(&mut self.layout, value),
            ConfigField::Controller => match read_controllers(value) {
                controllers if controllers != self.controllers => {
                    self.controllers = controllers;
                    true
                }
                _ => false,
            },
            _ => false,
        }
    }

    /// **Forget one stored value, leaving the port as though the row had never
    /// been written.** Only a field that knows how to be forgotten answers
    /// `true`, and only that answer takes the row off disk: a field that is
    /// mirrored here but not listed would otherwise lose its row and keep its
    /// value, which is the two disagreeing until the next restart decides.
    pub(crate) fn remove_config(&mut self, key: ConfigKey) -> bool {
        let Some(field) = ConfigField::from_key(&key) else {
            return false;
        };

        match field {
            ConfigField::Virtual => {
                self.virtual_instrument = false;
                true
            }
            field => forget_style(&mut self.style, &mut self.layout, field),
        }
    }

    /// This port's configuration, as it would be stored.
    pub(crate) fn config(&self, field: ConfigField) -> Option<Value> {
        let value = match field {
            ConfigField::Name => self.name.clone(),
            ConfigField::Channel => self.channel.as_prop_value().into_owned(),
            ConfigField::Color | ConfigField::TextColor => self.style.config(field)?,
            ConfigField::Desktop => return flag_config(self.desktop),
            ConfigField::Connected => return flag_config(self.connected),
            ConfigField::Disconnectable => return flag_config(self.disconnectable),
            ConfigField::AutoOutputDelay => return flag_config(self.auto_output_delay),
            ConfigField::Device => return flag_config(self.device),
            ConfigField::AppHold => return Some(self.app_hold.to_value()),
            ConfigField::MidiEnabled => return flag_config(self.midi_enabled),
            ConfigField::Width => return units_config(self.width),
            ConfigField::StripLayout => return self.layout.clone(),
            ConfigField::Controller => return controllers_config(&self.controllers),
            _ => return None,
        };

        Some(Value::from(value))
    }
}

/// A port's controllers, as the one value its row keeps them in. Written as the
/// ids' own text so a row is readable. An empty list must overwrite an old join.
fn controllers_config(controllers: &[api::ControllerId]) -> Option<Value> {
    let ids = controllers
        .iter()
        .map(|id| id.to_string())
        .collect::<Vec<_>>();

    api::value_of(&ids)
}

/// The same, read back. A row this build cannot make sense of leaves the port
/// with no controllers rather than with half of them.
fn read_controllers(value: &Value) -> Vec<api::ControllerId> {
    let Some(ids) = value.decode::<Vec<String>>() else {
        return Vec::new();
    };

    ids.iter().filter_map(|id| id.parse().ok()).collect()
}

impl<'a> SharedState<'a> {
    /// Get ports.
    #[inline]
    pub(crate) fn ports(&self) -> &Mutex<HashMap<PortId, Port>> {
        &self.inner.ports
    }

    /// Whether a strip's rules may make links, which a disconnected strip's do
    /// not. A port that is gone has nothing to hold its rules back.
    pub(crate) fn port_connected(&self, port: PortId) -> bool {
        self.inner
            .ports
            .lock()
            .get(&port)
            .is_none_or(|p| p.connected)
    }

    /// Lock and return information on input ports.
    #[inline]
    pub(crate) fn shared_ports(&self) -> SharedPorts<'_> {
        let ports = self.inner.ports.lock();
        SharedPorts { ports }
    }

    /// The port-side half of [`SharedState::begin_take_player_load`]. Only an
    /// output port can host one -- an input port receives external signal
    /// into the desk, so nothing downstream of it would ever play the take
    /// back out.
    pub(crate) fn begin_port_take_player_load(&self, id: PortId) -> Result<u64> {
        let mut ports = self.ports().lock();
        let port = ports
            .get_mut(&id)
            .ok_or_else(|| anyhow::anyhow!("No such port"))?;
        anyhow::ensure!(
            port.direction == Direction::Output,
            "Only an output port can host a take player"
        );
        anyhow::ensure!(port.kind.channels() != 0, "Port has no audio channels");
        port.player_revision = port.player_revision.wrapping_add(1);
        Ok(port.player_revision)
    }

    /// The port-side half of [`SharedState::attach_take_player`].
    pub(crate) fn attach_port_take_player(
        &self,
        id: PortId,
        revision: u64,
        player: Arc<crate::tracks::player::Player>,
    ) -> Result<()> {
        {
            let mut ports = self.ports().lock();
            let port = ports
                .get_mut(&id)
                .ok_or_else(|| anyhow::anyhow!("Port was removed while loading"))?;
            anyhow::ensure!(
                port.player_revision == revision,
                "Player load was superseded"
            );
            anyhow::ensure!(port.kind.channels() != 0, "Port has no audio channels");
            port.take_player = Some(player);
        }
        self.notify(ClientEvent::PortPlayerChanged(id));
        Ok(())
    }

    /// The port-side half of [`SharedState::take_player`].
    pub(crate) fn port_take_player(&self, id: PortId) -> api::TakePlayerResponse {
        let ports = self.ports().lock();
        let Some(port) = ports.get(&id) else {
            return api::TakePlayerResponse {
                player: None,
                error: Some(api::TakePlayerError::Missing),
            };
        };
        api::TakePlayerResponse {
            player: port
                .take_player
                .as_ref()
                .map(|p| p.state(self.graph_rate(), port.player_revision)),
            error: None,
        }
    }

    /// The port-side half of [`SharedState::control_take_player`].
    pub(crate) fn control_port_take_player(
        &self,
        id: PortId,
        command: api::TakePlayerCommand,
        revision: u64,
    ) -> Result<()> {
        {
            let mut ports = self.ports().lock();
            let port = ports
                .get_mut(&id)
                .ok_or_else(|| anyhow::anyhow!("No such port"))?;
            anyhow::ensure!(
                revision == 0 || revision == port.player_revision,
                "Player load was superseded"
            );
            if matches!(command, api::TakePlayerCommand::Unload) {
                port.player_revision = port.player_revision.wrapping_add(1);
                if let Some(player) = port.take_player.take() {
                    player.command(command);
                    self.inner.retired_take_players.lock().push(player);
                }
            } else {
                let player = port
                    .take_player
                    .as_ref()
                    .ok_or_else(|| anyhow::anyhow!("No take is loaded"))?;
                player.command(command);
            }
        }
        self.notify(ClientEvent::PortPlayerChanged(id));
        Ok(())
    }

    /// Add a port, named after the side it is on.
    pub(crate) fn add_port(
        &self,
        direction: api::Direction,
        kind: Kind,
        midi_enabled: bool,
    ) -> PortId {
        let mut ports = self.inner.ports.lock();

        let taken = ports
            .values()
            .filter(|p| p.direction == direction)
            .map(|p| p.name.as_str())
            .collect::<std::collections::HashSet<_>>();

        let name = next_name(direction.port_name(), &taken);

        let port_id = PortId::random();
        let order = ports.len() as u32;
        ports.insert(
            port_id,
            Port::new(
                direction,
                port_id,
                order,
                name,
                Channel::Mono,
                kind,
                midi_enabled,
                Style::seeded(port_id.get()),
            ),
        );

        drop(ports);

        self.notify_created(ClientEvent::PortUpdated(port_id));

        for field in ConfigField::PORT {
            self.notify_created(ClientEvent::PortConfigChanged(port_id, field.key()));
        }

        port_id
    }

    /// **Add a MIDI port under a chosen identifier and say whose it is.** Only a
    /// controller handed to the application at startup needs this: a desk's own
    /// ports come back from the database already saying which controllers read
    /// them.
    pub(crate) fn add_controller_port(
        &self,
        id: PortId,
        direction: api::Direction,
        controller: api::ControllerId,
    ) {
        self.add_port_with_id(id, direction, true);

        if let Some(value) = controllers_config(&[controller]) {
            self.set_port_config(id, ConfigField::Controller.key(), value);
        }
    }

    /// Add a port under an identifier the caller chose.
    pub(crate) fn add_port_with_id(
        &self,
        id: PortId,
        direction: api::Direction,
        midi_enabled: bool,
    ) -> PortId {
        let mut ports = self.inner.ports.lock();

        let taken = ports
            .values()
            .filter(|p| p.direction == direction)
            .map(|p| p.name.as_str())
            .collect::<std::collections::HashSet<_>>();

        let name = next_name(direction.port_name(), &taken);
        let order = ports.len() as u32;

        ports.insert(
            id,
            Port::new(
                direction,
                id,
                order,
                name,
                Channel::Mono,
                if midi_enabled { Kind::None } else { Kind::Mono },
                midi_enabled,
                Style::seeded(id.get()),
            ),
        );

        drop(ports);
        self.notify_created(ClientEvent::PortUpdated(id));

        for field in ConfigField::PORT {
            self.notify_created(ClientEvent::PortConfigChanged(id, field.key()));
        }

        id
    }

    /// Store one of a port's configuration values.
    pub(crate) fn set_port_config(&self, port_id: PortId, key: ConfigKey, value: Value) {
        self.set_port_config_inner(port_id, key, value, self.origin);
    }

    /// Store one the desk decided on, and tell everybody, where the desk rather
    /// than a browser decided it. A controller's ports are named after it, and
    /// the browser that renamed it must not be the one place the name does not
    /// land.
    pub(crate) fn restate_port_config(&self, port_id: PortId, key: ConfigKey, value: Value) {
        self.set_port_config_inner(port_id, key, value, ChannelId::NONE);
    }

    fn set_port_config_inner(
        &self,
        port_id: PortId,
        key: ConfigKey,
        value: Value,
        origin: ChannelId,
    ) {
        let mut claimed = false;
        let mut reconnected = false;
        let mut relinked = Vec::new();
        {
            let mut ports = self.inner.ports.lock();

            let Some(port) = ports.get_mut(&port_id) else {
                return;
            };

            if ConfigField::from_key(&key) == Some(ConfigField::Controller) {
                claimed = std::mem::take(&mut port.controller_managed);
            }

            if !port.set_config(key, &value) && !claimed {
                return;
            }

            match ConfigField::from_key(&key) {
                Some(ConfigField::MidiEnabled) => {
                    let links = self.inner.graph_links.lock();
                    self.discard_unrouted_virtual_inject(&ports, &links);
                }
                // A strip that no longer offers to be disconnected is connected,
                // or it would be left with no switch to connect it again.
                Some(ConfigField::Disconnectable) if !port.disconnectable && !port.connected => {
                    port.connected = true;
                    reconnected = true;
                    let links = self.inner.graph_links.lock();
                    relinked.extend(
                        links
                            .iter()
                            .filter(|(_, link)| link.port == port_id)
                            .map(|(&id, _)| id),
                    );
                    self.discard_unrouted_virtual_inject(&ports, &links);
                }
                Some(ConfigField::Connected) => {
                    let links = self.inner.graph_links.lock();
                    relinked.extend(
                        links
                            .iter()
                            .filter(|(_, link)| link.port == port_id)
                            .map(|(&id, _)| id),
                    );
                    self.discard_unrouted_virtual_inject(&ports, &links);
                }
                _ => {}
            }
        }

        self.inner
            .notify(origin, ClientEvent::PortConfigChanged(port_id, key));

        if reconnected {
            self.as_desk().notify(ClientEvent::PortConfigChanged(
                port_id,
                ConfigField::Connected.key(),
            ));
        }

        // The backends read a rule's links afresh when it is updated, and only
        // then, so connecting or disconnecting the strip restates every rule.
        for id in relinked {
            self.as_desk()
                .notify(ClientEvent::GraphLinkUpdated(port_id, id));
        }

        if claimed {
            self.as_desk().notify(ClientEvent::PortConfigChanged(
                port_id,
                ConfigField::ControllerManaged.key(),
            ));
        }

        if matches!(
            ConfigField::from_key(&key),
            Some(ConfigField::MidiEnabled | ConfigField::AutoOutputDelay)
        ) {
            self.as_desk().notify(ClientEvent::PortUpdated(port_id));
        }
    }

    /// **Take one of a port's configuration values off the desk and off disk.**
    /// Not the same as storing a default over it: a row that means nothing any
    /// more should not still be there saying it, and a reader of a later
    /// vintage should find nothing rather than find a settled `false`.
    pub(crate) fn remove_port_config(&self, port_id: PortId, key: ConfigKey) {
        {
            let mut ports = self.inner.ports.lock();

            let Some(port) = ports.get_mut(&port_id) else {
                return;
            };

            if !port.remove_config(key) {
                return;
            }
        }

        self.inner
            .notify(self.origin, ClientEvent::PortConfigRemoved(port_id, key));
    }

    /// Set a port's channel layout.
    pub(crate) fn set_port_kind(&self, port_id: PortId, kind: Kind) {
        let (moved, removed) = {
            let mut ports = self.inner.ports.lock();
            let Some(port) = ports.get_mut(&port_id) else {
                return;
            };

            if port.kind == kind {
                return;
            }

            let old_width = port.kind.channels();
            port.kind = kind;
            let width = kind.channels();
            let mut links = self.inner.graph_links.lock();
            let mut moved = Vec::new();
            let mut removed = Vec::new();

            links.retain(|&id, link| {
                if link.port != port_id {
                    return true;
                }

                let api::LinkTarget::Port { channel } = &mut link.target else {
                    return true;
                };

                if *channel as usize == old_width {
                    *channel = width as u32;
                    moved.push(id);
                    return true;
                }

                if *channel as usize >= width {
                    removed.push(id);
                    return false;
                }

                true
            });

            self.discard_unrouted_virtual_inject(&ports, &links);
            (moved, removed)
        };

        for id in moved {
            self.notify_created(ClientEvent::GraphLinkUpdated(port_id, id));
        }

        for id in removed {
            self.notify_created(ClientEvent::GraphLinkRemoved(port_id, id));
        }

        self.notify(ClientEvent::PortUpdated(port_id));
    }

    /// Remove the given port, on behalf of the client that asked.
    pub(crate) fn remove_port(&self, port_id: PortId) {
        if !self.controllers_of(port_id).is_empty() {
            return;
        }

        self.remove_port_inner(port_id, self.origin, |_| true);
    }

    pub(crate) fn retire_managed_controller_port(&self, port_id: PortId) {
        // Check ownership under the removal lock: a concurrent raw write that
        // claimed the row must prevent retirement.
        self.remove_port_inner(port_id, ChannelId::NONE, |port| port.controller_managed);
    }

    pub(super) fn remove_port_inner(
        &self,
        port_id: PortId,
        origin: ChannelId,
        remove: impl FnOnce(&Port) -> bool,
    ) {
        let mut ports = self.inner.ports.lock();

        if !ports.get(&port_id).is_some_and(remove) {
            return;
        }

        if ports.remove(&port_id).is_some() {
            for port in ports.values_mut() {
                port.outputs.remove(&port_id);
            }

            let removed = {
                let mut graph_links = self.inner.graph_links.lock();
                let removed = graph_links
                    .iter()
                    .filter(|(_, gl)| gl.port == port_id)
                    .map(|(&id, _)| id)
                    .collect::<Vec<_>>();

                for id in &removed {
                    graph_links.remove(id);
                }
                self.discard_unrouted_virtual_inject(&ports, &graph_links);
                removed
            };
            drop(ports);

            self.forget_midi_source(port_id);
            self.as_desk()
                .remove_config(api::MidiWatch::key(api::MidiWatchTarget::Port {
                    id: port_id,
                }));

            self.restate_arrangement(&ClientEvent::PortRemoved(port_id));
            self.inner.notify(origin, ClientEvent::PortRemoved(port_id));

            for id in removed {
                self.notify_created(ClientEvent::GraphLinkRemoved(port_id, id));
            }

            {
                let mut buses = self.inner.buses.lock();

                for bus in buses.values_mut() {
                    bus.inputs.remove(&port_id);
                    bus.outputs.remove(&port_id);
                }
            }

            {
                let mut plugins = self.inner.plugins.lock();

                for chain in plugins.values_mut() {
                    for plugin in chain.iter_mut() {
                        plugin.taps.retain(|tap| tap.to.port() != Some(port_id));
                    }
                }
            }

            self.drop_dca_assignments(DcaTarget::Port { id: port_id });
            self.drop_tracks(TrackTarget::Port { id: port_id });
            self.drop_chain(ChainHost::Port { id: port_id });
        }
    }

    /// Write down what the mixer says reaches these ports, and tell every
    /// surface whose answer moved.
    ///
    /// **The audio backend is not told**, for the reason
    /// [`SharedState::set_bus_carries`] gives: it is the one that said so.
    pub(crate) fn set_port_carries(&self, changed: &[(PortId, Carries)]) {
        for &(port_id, carries) in changed {
            let moved = match self.inner.ports.lock().get_mut(&port_id) {
                Some(port) if port.carries != carries => {
                    port.carries = carries;
                    true
                }
                _ => false,
            };

            if moved {
                self.notify_observers(ClientEvent::PortCarriesChanged(port_id));
            }
        }
    }

    /// Enable or disable spectrum analysis for a port.
    pub(crate) fn set_port_analyze(&self, port_id: PortId, analyze: bool) {
        let mut ports = self.inner.ports.lock();

        let Some(port) = ports.get_mut(&port_id) else {
            return;
        };

        if port.analyze == analyze {
            return;
        }

        port.analyze = analyze;
        drop(ports);
        self.notify(ClientEvent::PortUpdated(port_id));
    }

    /// Set the taps a port's meters read.
    pub(crate) fn set_port_meter_taps(&self, port_id: PortId, meter: MeterTaps) {
        let mut ports = self.inner.ports.lock();

        let Some(port) = ports.get_mut(&port_id) else {
            return;
        };

        if port.meter_taps == meter {
            return;
        }

        port.meter_taps = meter;
        drop(ports);
        self.notify(ClientEvent::PortUpdated(port_id));
    }

    /// Set the input trim of a port.
    pub(crate) fn set_port_trim(&self, port_id: PortId, trim: f32) {
        let trim = api::clamp_trim(trim);

        {
            let mut ports = self.inner.ports.lock();

            let Some(port) = ports.get_mut(&port_id) else {
                return;
            };

            if port.direction != Direction::Input || port.trim == trim {
                return;
            }

            port.trim = trim;
            port.trim_control.store(trim);
        }

        self.mark_state_dirty();
    }

    /// Set the gain an output port applies on the way out to its device. Only
    /// an output has one: an input port's signal has not reached a device yet.
    pub(crate) fn set_port_output_gain(&self, port_id: PortId, output_gain: f32) {
        let output_gain = api::clamp_output_gain(output_gain);

        {
            let mut ports = self.inner.ports.lock();

            let Some(port) = ports.get_mut(&port_id) else {
                return;
            };

            if port.direction != Direction::Output || port.output_gain == output_gain {
                return;
            }

            port.output_gain = output_gain;
            port.output_gain_control.store(output_gain);
        }

        self.mark_state_dirty();
    }

    /// Set how long an output port holds its signal back on the way to its
    /// device.
    pub(crate) fn set_port_output_delay(&self, port_id: PortId, output_delay: u32) {
        let output_delay = api::clamp_output_delay(output_delay);

        {
            let mut ports = self.inner.ports.lock();

            let Some(port) = ports.get_mut(&port_id) else {
                return;
            };

            if port.direction != Direction::Output || port.output_delay == output_delay {
                return;
            }

            port.output_delay = output_delay;
        }

        self.notify(ClientEvent::PortUpdated(port_id));
    }

    /// Override whether an output port hands its device's latency back
    /// upstream, or with `None` leave it to the desk's latency compensation,
    /// which also takes the stored override off disk.
    pub(crate) fn set_port_report_latency(&self, port_id: PortId, report_latency: Option<bool>) {
        {
            let mut ports = self.inner.ports.lock();

            let Some(port) = ports.get_mut(&port_id) else {
                return;
            };

            if port.direction != Direction::Output || port.report_latency == report_latency {
                return;
            }

            port.report_latency = report_latency;
        }

        if report_latency.is_none() {
            self.notify(ClientEvent::PortConfigRemoved(
                port_id,
                ConfigField::ReportLatency.key(),
            ));
        }

        self.notify(ClientEvent::PortUpdated(port_id));
    }

    /// Set which of a port's channels are inverted.
    pub(crate) fn set_port_polarity(&self, port_id: PortId, polarity: Polarity) {
        {
            let mut ports = self.inner.ports.lock();

            let Some(port) = ports.get_mut(&port_id) else {
                return;
            };

            if port.direction != Direction::Input || port.polarity == polarity {
                return;
            }

            port.polarity = polarity;
            port.polarity_control.store(polarity);
        }

        self.mark_state_dirty();
    }

    /// Set the balance of a port.
    pub(crate) fn set_port_balance(&self, port_id: PortId, balance: f32) {
        let balance = api::clamp_balance(balance);

        {
            let mut ports = self.inner.ports.lock();

            let Some(port) = ports.get_mut(&port_id) else {
                return;
            };

            if !port.kind.is_stereo() || port.balance == balance {
                return;
            }

            port.balance = balance;
            port.balance_control.store(balance);
        }

        self.mark_state_dirty();
    }

    /// Reorder the given port.
    pub(crate) fn reorder_port(&self, port_id: PortId, delta: i32) {
        let Ok(delta) = isize::try_from(delta) else {
            return;
        };

        let owned = self.controller_ports();

        let mut ports = self.inner.ports.lock();

        let Some(direction) = ports.get(&port_id).map(|p| p.direction) else {
            return;
        };

        let mut sort = ports
            .values()
            .filter(|p| p.direction == direction && !owned.contains(&p.id))
            .map(|p| (p.order, p.id))
            .collect::<Vec<_>>();

        sort.sort();

        let Some((current, new)) = sort
            .iter()
            .position(|(_, id)| *id == port_id)
            .map(|o| (o, o.saturating_add_signed(delta)))
        else {
            return;
        };

        let value = sort.remove(current);
        sort.insert(new.min(sort.len()), value);

        let mut changed = false;

        for (new_order, (order, id)) in sort.into_iter().enumerate() {
            let new_order = new_order as u32;

            if order != new_order
                && let Some(p) = ports.get_mut(&id)
            {
                p.order = new_order;
                changed = true;
            }
        }

        if changed {
            self.notify(ClientEvent::PortsReordered);
        }
    }

    /// Designate an output port as somewhere the solo cue is heard, or stop it
    /// being one.
    pub(crate) fn set_port_monitor(&self, port_id: PortId, monitor: bool) {
        {
            let mut ports = self.inner.ports.lock();

            let Some(port) = ports.get_mut(&port_id) else {
                return;
            };

            if port.direction != Direction::Output || port.monitor == monitor {
                return;
            }

            port.monitor = monitor;
        }

        self.notify(ClientEvent::PortUpdated(port_id));
    }

    /// Set the audio map of a direct route, which also passes supported MIDI.
    pub(crate) fn set_port_output_channels(
        &self,
        from_port: PortId,
        to_port: PortId,
        channels: ChannelMap,
    ) {
        if !self.wires_agree(from_port, to_port) {
            return;
        }

        {
            let mut ports = self.inner.ports.lock();

            if ports.get(&to_port).map(|p| p.direction) != Some(Direction::Output) {
                return;
            }

            let Some(from) = ports
                .get_mut(&from_port)
                .filter(|p| p.direction == Direction::Input)
            else {
                return;
            };

            from.outputs.entry(to_port).or_default().channels = channels;
        }

        self.notify(ClientEvent::PortOutputUpdated(from_port, to_port));
    }

    /// Set where a direct out reads the source strip.
    pub(crate) fn set_port_output_insertion(
        &self,
        from_port: PortId,
        to_port: PortId,
        insertion: Insertion,
    ) {
        {
            let mut ports = self.inner.ports.lock();

            if ports.get(&to_port).map(|p| p.direction) != Some(Direction::Output) {
                return;
            }

            let Some(from) = ports
                .get_mut(&from_port)
                .filter(|p| p.direction == Direction::Input)
            else {
                return;
            };

            let output = from.outputs.entry(to_port).or_insert(PortOutput {
                channels: ChannelMap::NONE,
                insertion,
            });

            if output.insertion == insertion {
                return;
            }

            output.insertion = insertion;
        }

        self.notify(ClientEvent::PortOutputUpdated(from_port, to_port));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shared::Shared;

    /// **A strip that stops offering to be disconnected is connected again**,
    /// and its rules are restated so the backends make their links: a strip
    /// left disconnected with its switch gone would have no way back.
    #[test]
    fn turning_off_disconnectable_connects_the_strip() {
        let shared = Shared::from_config(
            &crate::config::Config::new(),
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let client = shared.notify_client();
        let state = client.shared();
        let id = state.add_port(Direction::Input, Kind::Stereo, false);
        state.add_graph_link(id, 0, api::Rule::equals("node.name", "headset"));

        state.set_port_config(id, ConfigField::Disconnectable.key(), Value::from(true));
        state.set_port_config(id, ConfigField::Connected.key(), Value::from(false));
        assert!(!state.port_connected(id));
        while client.next().is_some() {}

        state.set_port_config(id, ConfigField::Disconnectable.key(), Value::from(false));

        assert!(state.port_connected(id));
        assert_eq!(
            state.ports().lock()[&id].config(ConfigField::Connected),
            Some(Value::from(true))
        );

        let (mut restated, mut announced) = (false, false);
        while let Some((_, event)) = client.next() {
            restated |= matches!(event, ClientEvent::GraphLinkUpdated(port, _) if port == id);
            announced |= matches!(
                event,
                ClientEvent::PortConfigChanged(port, key)
                    if port == id && key == ConfigField::Connected.key()
            );
        }
        assert!(restated, "the strip's rules must be restated");
        assert!(
            announced,
            "the change to connected must be announced and stored"
        );
    }

    #[test]
    fn midi_support_does_not_change_the_audio_layout() {
        let shared = Shared::from_config(
            &crate::config::Config::new(),
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let client = shared.notify_client();
        let state = client.shared();
        let id = state.add_port(Direction::Input, Kind::Stereo, false);
        while client.next().is_some() {}

        state.set_port_config(id, ConfigField::MidiEnabled.key(), Value::from(true));
        {
            let ports = state.ports().lock();
            assert!(ports[&id].midi_enabled);
            assert_eq!(ports[&id].kind, Kind::Stereo);
        }

        let mut told = false;
        while let Some((_, event)) = client.next() {
            told |= matches!(event, ClientEvent::PortUpdated(port) if port == id);
        }
        assert!(told, "the backend must provision the added MIDI endpoint");

        state.set_port_config(id, ConfigField::MidiEnabled.key(), Value::from(false));
        let ports = state.ports().lock();
        assert!(!ports[&id].midi_enabled);
        assert_eq!(ports[&id].kind, Kind::Stereo);
        assert_eq!(
            ports[&id].config(ConfigField::MidiEnabled),
            Some(Value::from(false))
        );
    }

    #[test]
    fn a_midi_rule_follows_width_changes_even_while_midi_is_disabled() {
        let shared = Shared::from_config(
            &crate::config::Config::new(),
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let state = shared.shared();
        let id = state.add_port(Direction::Input, Kind::Stereo, true);
        state.add_graph_link(id, 1, api::Rule::equals("node.name", "audio"));
        state.add_graph_link(id, 2, crate::shared::virtual_instrument::rule());
        let midi = *state
            .graph_links()
            .lock()
            .iter()
            .find(|(_, link)| link.channel() == Some(2))
            .unwrap()
            .0;

        state.set_port_config(id, ConfigField::MidiEnabled.key(), Value::from(false));
        state.set_port_kind(id, Kind::Mono);
        assert_eq!(
            state.graph_links().lock().len(),
            1,
            "the removed audio channel cannot become MIDI"
        );
        assert_eq!(state.graph_links().lock()[&midi].channel(), Some(1));

        state.set_port_kind(id, Kind::None);
        assert_eq!(state.graph_links().lock()[&midi].channel(), Some(0));
        state.set_port_config(id, ConfigField::MidiEnabled.key(), Value::from(true));
        state.set_port_kind(id, Kind::Stereo);
        assert_eq!(state.graph_links().lock()[&midi].channel(), Some(2));
        assert!(state.ports().lock()[&id].midi_enabled);
    }

    #[test]
    fn a_width_change_leaves_device_rules_in_place() {
        let shared = Shared::from_config(
            &crate::config::Config::new(),
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let state = shared.shared();
        let id = state.add_port(Direction::Input, Kind::Stereo, false);
        let target = api::LinkTarget::Node {
            layout: api::Layout::From { channel: 1 },
        };
        let link = state
            .add_graph_link_target(id, target, api::Rule::equals("node.name", "mic"))
            .unwrap();

        for kind in [Kind::Mono, Kind::None, Kind::Stereo] {
            state.set_port_kind(id, kind);
            assert_eq!(state.graph_links().lock()[&link].target, target, "{kind:?}");
        }
    }

    #[test]
    fn a_midi_endpoint_is_offered_only_when_enabled() {
        let shared = Shared::from_config(
            &crate::config::Config::new(),
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let state = shared.shared();
        let id = state.add_port(Direction::Input, Kind::Stereo, false);
        state.add_graph_link(id, 2, api::Rule::always());
        assert!(state.graph_links().lock().is_empty());
        state.set_port_config(id, ConfigField::MidiEnabled.key(), Value::from(true));
        state.add_graph_link(id, 2, api::Rule::always());
        assert_eq!(state.graph_links().lock().len(), 1);
        state.add_graph_link(id, 3, api::Rule::always());
        assert_eq!(state.graph_links().lock().len(), 1);
    }

    #[test]
    fn a_channel_without_audio_can_send_notes_to_a_bus() {
        let config = crate::config::Config::new();
        let bus = *config.buses.keys().next().unwrap();
        let shared =
            Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .unwrap();
        let state = shared.shared();
        let id = state.add_port(Direction::Input, Kind::None, true);
        state.set_bus_input_channels(bus, id, ChannelMap::AUTO);
        assert!(state.buses().lock()[&bus].inputs[&id].enabled);
        state.set_bus_input_channels(bus, id, ChannelMap::NONE);
        assert!(!state.buses().lock()[&bus].inputs[&id].enabled);
    }

    #[test]
    fn direct_routes_accept_either_half_of_a_mixed_channel() {
        let shared = Shared::from_config(
            &crate::config::Config::new(),
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let state = shared.shared();
        let source = state.add_port(Direction::Input, Kind::Stereo, true);
        let audio = state.add_port(Direction::Output, Kind::Stereo, false);
        let midi = state.add_port(Direction::Output, Kind::None, true);
        state.set_port_output_channels(source, audio, ChannelMap::AUTO);
        state.set_port_output_channels(source, midi, ChannelMap::AUTO);
        let ports = state.ports().lock();
        assert_eq!(ports[&source].outputs.len(), 2);
    }
}
