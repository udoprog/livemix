use super::super::*;

/// Shared collection of buses.
pub struct SharedBuses<'a> {
    buses: MutexGuard<'a, HashMap<BusId, Bus>>,
}

impl SharedBuses<'_> {
    /// Get a reference to a bus.
    #[inline]
    pub(crate) fn get(&self, bus_id: &BusId) -> Option<&Bus> {
        self.buses.get(bus_id)
    }

    /// Iterate over buses.
    #[inline]
    pub(crate) fn values(&self) -> impl Iterator<Item = &Bus> {
        self.buses.values()
    }
}

/// One source feeding a bus.
#[derive(Debug, Clone)]
pub struct BusInput {
    pub(crate) enabled: bool,
    pub(crate) state: State,
    pub(crate) balance: f32,
    pub(crate) analyze: bool,
    pub(crate) meter_insertion: Insertion,
    pub(crate) insertion: Insertion,
    pub(crate) channels: ChannelMap,
    pub(crate) control: Arc<AtomicState>,
    pub(crate) balance_control: Arc<AtomicValue>,
    pub(crate) meter: Arc<AtomicMeter>,
    pub(crate) spectra: [Arc<AtomicSpectrum>; Insertion::TAPS],
}

impl BusInput {
    /// Construct a bus input from its enabled flag and state, seeding the
    /// lock-free control mirror.
    #[inline]
    pub(crate) fn new(
        enabled: bool,
        state: State,
        balance: f32,
        analyze: bool,
        meter_insertion: Insertion,
        insertion: Insertion,
        channels: ChannelMap,
    ) -> Self {
        Self {
            enabled,
            analyze,
            meter_insertion,
            insertion,
            channels,
            control: AtomicState::shared(state),
            balance_control: AtomicValue::shared(balance),
            meter: AtomicMeter::shared(MeterLevels::default()),
            spectra: std::array::from_fn(|_| AtomicSpectrum::shared()),
            state,
            balance,
        }
    }
}

impl Default for BusInput {
    #[inline]
    fn default() -> Self {
        Self::new(
            false,
            State::default(),
            0.0,
            false,
            Insertion::PostFaderEffects,
            Insertion::PostFaderEffects,
            ChannelMap::AUTO,
        )
    }
}

/// One destination the bus mix is delivered to.
#[derive(Debug, Clone, Default)]
pub struct BusOutput {
    pub(crate) channels: ChannelMap,
}

/// A bus: a mix of the sources routed into it, delivered to the ports routed out
/// of it.
pub struct Bus {
    pub(crate) take_player: Option<Arc<crate::tracks::player::Player>>,
    pub(crate) player_revision: u64,
    pub(crate) id: BusId,
    pub(crate) order: u32,
    pub(crate) name: String,
    pub(crate) style: Style,
    pub(crate) kind: Kind,
    /// Whether this bus takes messages, beside the samples its [`Kind`] says it
    /// takes. **A bus answers the same two questions a port does**, and the two
    /// are independent: a stereo bus may take notes as well, and a bus set to no
    /// audio layout at all is a bus of notes.
    pub(crate) midi_enabled: bool,
    /// What actually reaches this bus, as the mixer last worked it out. Held
    /// here so the surface can be told; nothing on this side decides it, and
    /// nothing on screen is drawn from it - see [`Carries`].
    pub(crate) carries: Carries,
    pub(crate) state: State,
    pub(crate) balance: f32,
    pub(crate) meter_taps: MeterTaps,
    pub(crate) analyze: bool,
    pub(crate) desktop: bool,
    pub(crate) width: u32,
    pub(crate) layout: Option<Value>,
    pub(crate) inputs: HashMap<PortId, BusInput>,
    pub(crate) outputs: HashMap<PortId, BusOutput>,
    pub(crate) record: bool,
    pub(crate) control: Arc<AtomicState>,
    pub(crate) balance_control: Arc<AtomicValue>,
    pub(crate) meter: Arc<AtomicMeter>,
    /// One reading per tap, published for the taps in `meter_taps`.
    pub(crate) tap_meters: [Arc<AtomicMeter>; Insertion::TAPS],
    pub(crate) arriving: Arc<AtomicMeter>,
    pub(crate) chain_meters: Arc<AtomicChainMeters>,
    pub(crate) spectra: [Arc<AtomicSpectrum>; Insertion::TAPS],
}

impl Bus {
    #[inline]
    fn new(id: BusId, order: u32, name: String, kind: Kind, midi_enabled: bool) -> Self {
        Self::from_state(
            id,
            order,
            name,
            kind,
            midi_enabled,
            Style::seeded(id.get()),
            State::default(),
            0.0,
            MeterTaps::DEFAULT,
            false,
        )
    }

    #[inline]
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
            ConfigField::Color | ConfigField::TextColor => self.style.set_config(field, value),
            ConfigField::Desktop => set_flag(&mut self.desktop, value),
            ConfigField::MidiEnabled => set_flag(&mut self.midi_enabled, value),
            ConfigField::Width => set_units(&mut self.width, value),
            ConfigField::StripLayout => set_layout(&mut self.layout, value),
            _ => false,
        }
    }

    /// Forget one stored value, as [`Port::remove_config`] does.
    pub(crate) fn remove_config(&mut self, key: ConfigKey) -> bool {
        ConfigField::from_key(&key)
            .is_some_and(|field| forget_style(&mut self.style, &mut self.layout, field))
    }

    /// This bus's configuration, as it would be stored.
    pub(crate) fn config(&self, field: ConfigField) -> Option<Value> {
        let value = match field {
            ConfigField::Name => self.name.clone(),
            ConfigField::Color | ConfigField::TextColor => self.style.config(field)?,
            ConfigField::Desktop => return flag_config(self.desktop),
            ConfigField::MidiEnabled => return flag_config(self.midi_enabled),
            ConfigField::Width => return units_config(self.width),
            ConfigField::StripLayout => return self.layout.clone(),
            _ => return None,
        };

        Some(Value::from(value))
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn from_state(
        id: BusId,
        order: u32,
        name: String,
        kind: Kind,
        midi_enabled: bool,
        style: Style,
        state: State,
        balance: f32,
        meter_taps: MeterTaps,
        analyze: bool,
    ) -> Self {
        Self {
            id,
            order,
            name,
            style,
            kind,
            midi_enabled,
            carries: Carries::configured(kind, midi_enabled),
            take_player: None,
            player_revision: 0,
            state,
            balance,
            meter_taps,
            analyze,
            desktop: false,
            width: api::STRIP_UNITS,
            layout: None,
            record: false,
            inputs: HashMap::new(),
            outputs: HashMap::new(),
            control: AtomicState::shared(state),
            balance_control: AtomicValue::shared(balance),
            meter: AtomicMeter::shared(MeterLevels::default()),
            tap_meters: std::array::from_fn(|_| AtomicMeter::shared(MeterLevels::default())),
            arriving: AtomicMeter::shared(MeterLevels::default()),
            chain_meters: AtomicChainMeters::shared(),
            spectra: std::array::from_fn(|_| AtomicSpectrum::shared()),
        }
    }
}

impl<'a> SharedState<'a> {
    /// Reserve a load without replacing a working player until file IO succeeds.
    /// A bus or an output port can host one; see the port-side twin in
    /// `ports.rs` for why a port needs its own `ensure!`s.
    pub(crate) fn begin_take_player_load(&self, target: TrackTarget) -> Result<u64> {
        let id = match target {
            TrackTarget::Port { id } => return self.begin_port_take_player_load(id),
            TrackTarget::Bus { id } => id,
        };

        let mut buses = self.buses().lock();
        let bus = buses
            .get_mut(&id)
            .ok_or_else(|| anyhow::anyhow!("No such bus"))?;
        anyhow::ensure!(bus.kind.channels() != 0, "Bus has no audio channels");
        bus.player_revision = bus.player_revision.wrapping_add(1);
        Ok(bus.player_revision)
    }

    pub(crate) fn attach_take_player(
        &self,
        target: TrackTarget,
        revision: u64,
        player: Arc<crate::tracks::player::Player>,
    ) -> Result<()> {
        let id = match target {
            TrackTarget::Port { id } => {
                return self.attach_port_take_player(id, revision, player);
            }
            TrackTarget::Bus { id } => id,
        };

        {
            let mut buses = self.buses().lock();
            let bus = buses
                .get_mut(&id)
                .ok_or_else(|| anyhow::anyhow!("Bus was removed while loading"))?;
            anyhow::ensure!(
                bus.player_revision == revision,
                "Player load was superseded"
            );
            anyhow::ensure!(bus.kind.channels() != 0, "Bus has no audio channels");
            bus.take_player = Some(player);
        }
        self.notify(ClientEvent::BusPlayerChanged(id));
        Ok(())
    }

    pub(crate) fn take_player(&self, target: TrackTarget) -> api::TakePlayerResponse {
        let id = match target {
            TrackTarget::Port { id } => return self.port_take_player(id),
            TrackTarget::Bus { id } => id,
        };

        let buses = self.buses().lock();
        let Some(bus) = buses.get(&id) else {
            return api::TakePlayerResponse {
                player: None,
                error: Some(api::TakePlayerError::Missing),
            };
        };
        api::TakePlayerResponse {
            player: bus
                .take_player
                .as_ref()
                .map(|p| p.state(self.graph_rate(), bus.player_revision)),
            error: None,
        }
    }

    pub(crate) fn control_take_player(
        &self,
        target: TrackTarget,
        command: api::TakePlayerCommand,
        revision: u64,
    ) -> Result<()> {
        let id = match target {
            TrackTarget::Port { id } => {
                return self.control_port_take_player(id, command, revision);
            }
            TrackTarget::Bus { id } => id,
        };

        {
            let mut buses = self.buses().lock();
            let bus = buses
                .get_mut(&id)
                .ok_or_else(|| anyhow::anyhow!("No such bus"))?;
            anyhow::ensure!(
                revision == 0 || revision == bus.player_revision,
                "Player load was superseded"
            );
            if matches!(command, api::TakePlayerCommand::Unload) {
                bus.player_revision = bus.player_revision.wrapping_add(1);
                if let Some(player) = bus.take_player.take() {
                    player.command(command);
                    self.inner.retired_take_players.lock().push(player);
                }
            } else {
                let player = bus
                    .take_player
                    .as_ref()
                    .ok_or_else(|| anyhow::anyhow!("No take is loaded"))?;
                player.command(command);
            }
        }
        self.notify(ClientEvent::BusPlayerChanged(id));
        Ok(())
    }

    /// Move a still-loaded player to a different destination without
    /// unloading it, so position and playing/paused state ride along instead
    /// of restarting -- the audio-thread mirror re-attaches to whichever host
    /// now carries the `Arc`, on the same rebuild that already follows a load
    /// or an unload. See [`SharedState::control_take_player`] for what
    /// `revision` guards against.
    pub(crate) fn move_take_player(
        &self,
        from: TrackTarget,
        to: TrackTarget,
        revision: u64,
    ) -> Result<()> {
        anyhow::ensure!(from != to, "Player is already at this destination");

        let mut buses = self.buses().lock();
        let mut ports = self.ports().lock();

        // Validate the destination before taking anything out of the source,
        // so a rejected move leaves the running player exactly where it was.
        match to {
            TrackTarget::Bus { id } => {
                let bus = buses
                    .get(&id)
                    .ok_or_else(|| anyhow::anyhow!("No such bus"))?;
                anyhow::ensure!(bus.kind.channels() != 0, "Bus has no audio channels");
            }
            TrackTarget::Port { id } => {
                let port = ports
                    .get(&id)
                    .ok_or_else(|| anyhow::anyhow!("No such port"))?;
                anyhow::ensure!(
                    port.direction == Direction::Output,
                    "Only an output port can host a take player"
                );
                anyhow::ensure!(port.kind.channels() != 0, "Port has no audio channels");
            }
        }

        let player = match from {
            TrackTarget::Bus { id } => {
                let bus = buses
                    .get_mut(&id)
                    .ok_or_else(|| anyhow::anyhow!("No such bus"))?;
                anyhow::ensure!(
                    revision == 0 || revision == bus.player_revision,
                    "Player load was superseded"
                );
                bus.player_revision = bus.player_revision.wrapping_add(1);
                bus.take_player
                    .take()
                    .ok_or_else(|| anyhow::anyhow!("No take is loaded"))?
            }
            TrackTarget::Port { id } => {
                let port = ports
                    .get_mut(&id)
                    .ok_or_else(|| anyhow::anyhow!("No such port"))?;
                anyhow::ensure!(
                    revision == 0 || revision == port.player_revision,
                    "Player load was superseded"
                );
                port.player_revision = port.player_revision.wrapping_add(1);
                port.take_player
                    .take()
                    .ok_or_else(|| anyhow::anyhow!("No take is loaded"))?
            }
        };

        match to {
            TrackTarget::Bus { id } => {
                let bus = buses
                    .get_mut(&id)
                    .ok_or_else(|| anyhow::anyhow!("Bus was removed while moving"))?;
                bus.player_revision = bus.player_revision.wrapping_add(1);
                bus.take_player = Some(player);
            }
            TrackTarget::Port { id } => {
                let port = ports
                    .get_mut(&id)
                    .ok_or_else(|| anyhow::anyhow!("Port was removed while moving"))?;
                port.player_revision = port.player_revision.wrapping_add(1);
                port.take_player = Some(player);
            }
        }

        drop(ports);
        drop(buses);

        for target in [from, to] {
            match target {
                TrackTarget::Bus { id } => self.notify(ClientEvent::BusPlayerChanged(id)),
                TrackTarget::Port { id } => self.notify(ClientEvent::PortPlayerChanged(id)),
            }
        }

        Ok(())
    }

    /// Get buses.
    #[inline]
    pub(crate) fn buses(&self) -> &Mutex<HashMap<BusId, Bus>> {
        &self.inner.buses
    }

    /// Lock and return information on buses.
    #[inline]
    pub(crate) fn shared_buses(&self) -> SharedBuses<'_> {
        let buses = self.inner.buses.lock();
        SharedBuses { buses }
    }

    /// Write down what the mixer says reaches these buses, and tell every
    /// surface whose answer moved.
    ///
    /// A lane tapping a changed bus needs another reconciliation: capture
    /// provisioning ran before this publication and read the previous Carries.
    /// Keep the event transient so this does not rewrite bus configuration.
    pub(crate) fn set_bus_carries(&self, changed: &[(BusId, Carries)]) {
        for &(bus_id, carries) in changed {
            let moved = match self.inner.buses.lock().get_mut(&bus_id) {
                Some(bus) if bus.carries != carries => {
                    bus.carries = carries;
                    true
                }
                _ => false,
            };

            if !moved {
                continue;
            }

            let captures = self
                .inner
                .tracks
                .lock()
                .values()
                .any(|track| track.target == Some(api::TrackTarget::Bus { id: bus_id }));
            if captures {
                self.notify(ClientEvent::BusCarriesChanged(bus_id));
            } else {
                self.notify_observers(ClientEvent::BusCarriesChanged(bus_id));
            }
        }
    }

    /// Enable or disable spectrum analysis for one source feeding a bus.
    pub(crate) fn set_bus_input_analyze(&self, bus_id: BusId, port: PortId, analyze: bool) {
        let changed = {
            let buses = self.inner.buses.lock();

            buses
                .get(&bus_id)
                .and_then(|b| b.inputs.get(&port))
                .is_some_and(|bi| bi.analyze != analyze)
        };

        if !changed {
            return;
        }

        self.update_bus_input(bus_id, port, |l| l.analyze = analyze);
    }

    /// Enable or disable spectrum analysis for a bus.
    pub(crate) fn set_bus_analyze(&self, bus_id: BusId, analyze: bool) {
        let mut buses = self.inner.buses.lock();

        let Some(bus) = buses.get_mut(&bus_id) else {
            return;
        };

        if bus.analyze == analyze {
            return;
        }

        bus.analyze = analyze;
        drop(buses);
        self.notify(ClientEvent::BusUpdated(bus_id));
    }

    /// Set the balance of a bus, across its own channels.
    pub(crate) fn set_bus_balance(&self, bus_id: BusId, balance: f32) {
        let balance = api::clamp_balance(balance);

        {
            let mut buses = self.inner.buses.lock();

            let Some(bus) = buses.get_mut(&bus_id) else {
                return;
            };

            if !bus.kind.is_stereo() || bus.balance == balance {
                return;
            }

            bus.balance = balance;
            bus.balance_control.store(balance);
        }

        self.mark_state_dirty();
    }

    /// Set the balance of one source feeding a bus.
    pub(crate) fn set_bus_input_balance(&self, bus_id: BusId, port: PortId, balance: f32) {
        let balance = api::clamp_balance(balance);

        {
            let mut buses = self.inner.buses.lock();

            let Some(input) = buses.get_mut(&bus_id).and_then(|b| b.inputs.get_mut(&port)) else {
                return;
            };

            if input.balance == balance {
                return;
            }

            input.balance = balance;
            input.balance_control.store(balance);
        }

        self.mark_state_dirty();
    }

    /// **Add a bus carrying what it was asked for.** A bus is given the two
    /// facts a port is given - an audio layout, which may be `None`, and whether
    /// it takes messages - rather than one of two signals, and neither answer
    /// forces the other. A bus asked for neither is allowed and greys, the same
    /// as a port asked for neither: what a strip is set up to carry is the
    /// user's to change afterwards, and refusing it here would only mean making
    /// a bus nobody wanted on the way to the one they did.
    pub(crate) fn add_bus(&self, kind: Kind, midi_enabled: bool) {
        let mut buses = self.inner.buses.lock();

        let taken = buses
            .values()
            .map(|b| b.name.as_str())
            .collect::<std::collections::HashSet<_>>();

        let name = next_name("bus", &taken);

        let bus_id = BusId::random();
        let order = buses.len() as u32;
        buses.insert(bus_id, Bus::new(bus_id, order, name, kind, midi_enabled));

        drop(buses);

        self.notify_created(ClientEvent::BusUpdated(bus_id));

        for field in ConfigField::BUS {
            self.notify_created(ClientEvent::BusConfigChanged(bus_id, field.key()));
        }
    }

    /// Store one of a bus's configuration values.
    ///
    /// **`MidiEnabled` is a column as well as a row.** It rides on
    /// [`BusUpdatedEvent`](api::BusUpdatedEvent) so a bus arrives carrying it the
    /// way a port does, and a surface that heard only the keyed row would
    /// otherwise still be holding the old answer.
    pub(crate) fn set_bus_config(&self, bus_id: BusId, key: ConfigKey, value: Value) {
        {
            let mut buses = self.inner.buses.lock();

            let Some(bus) = buses.get_mut(&bus_id) else {
                return;
            };

            if !bus.set_config(key, &value) {
                return;
            }
        }

        self.notify(ClientEvent::BusConfigChanged(bus_id, key));

        if ConfigField::from_key(&key) == Some(ConfigField::MidiEnabled) {
            self.notify(ClientEvent::BusUpdated(bus_id));
        }
    }

    /// Take one of a bus's configuration values off the desk and off disk. See
    /// [`SharedState::remove_port_config`].
    pub(crate) fn remove_bus_config(&self, bus_id: BusId, key: ConfigKey) {
        {
            let mut buses = self.inner.buses.lock();

            let Some(bus) = buses.get_mut(&bus_id) else {
                return;
            };

            if !bus.remove_config(key) {
                return;
            }
        }

        self.notify(ClientEvent::BusConfigRemoved(bus_id, key));
    }

    /// Set a bus's channel layout: how wide the mix is.
    pub(crate) fn set_bus_kind(&self, bus_id: BusId, kind: Kind) {
        {
            let mut buses = self.inner.buses.lock();

            let Some(bus) = buses.get_mut(&bus_id) else {
                return;
            };

            if bus.kind == kind {
                return;
            }

            bus.kind = kind;
        }

        self.notify(ClientEvent::BusUpdated(bus_id));
    }

    /// Remove the given bus.
    pub(crate) fn remove_bus(&self, bus_id: BusId) {
        let mut buses = self.inner.buses.lock();

        if buses.remove(&bus_id).is_some() {
            self.forget_midi_subject(api::MidiSubject::Bus { id: bus_id });
            drop(buses);
            self.as_desk()
                .remove_config(api::MidiWatch::key(api::MidiWatchTarget::Bus {
                    id: bus_id,
                }));
            self.notify(ClientEvent::BusRemoved(bus_id));
            self.drop_dca_assignments(DcaTarget::Bus { id: bus_id });
            self.drop_tracks(TrackTarget::Bus { id: bus_id });
            self.drop_chain(ChainHost::Bus { id: bus_id });
        }
    }

    /// Reorder the given bus.
    pub(crate) fn reorder_bus(&self, bus_id: BusId, delta: i32) {
        let Ok(delta) = isize::try_from(delta) else {
            return;
        };

        let mut buses = self.inner.buses.lock();

        let mut sort = buses.values().map(|p| (p.order, p.id)).collect::<Vec<_>>();
        sort.sort();

        let Some((current, new)) = sort
            .iter()
            .position(|(_, id)| *id == bus_id)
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
                && let Some(p) = buses.get_mut(&id)
            {
                p.order = new_order;
                changed = true;
            }
        }

        if changed {
            self.notify(ClientEvent::BusesReordered);
        }
    }

    /// Edit one source feeding a bus, creating it if this is the first thing
    /// said about it.
    ///
    /// **A port that is not there is refused**, for the reason written out on
    /// [`SharedState::set_bus_output_channels`]: the row it would persist names
    /// a port by foreign key, and the insert takes the daemon down rather than
    /// failing quietly. `ports` is read and released before `buses` is taken.
    pub(crate) fn update_bus_input(
        &self,
        bus_id: BusId,
        port: PortId,
        f: impl FnOnce(&mut BusInput),
    ) {
        if !self.inner.ports.lock().contains_key(&port) {
            return;
        }

        let mut buses = self.buses().lock();

        let Some(entry) = buses.get_mut(&bus_id) else {
            return;
        };

        let data = match entry.inputs.entry(port) {
            Entry::Vacant(e) => e.insert(BusInput::default()),
            Entry::Occupied(e) => e.into_mut(),
        };

        f(data);
        data.control.store(data.state);

        self.notify(ClientEvent::BusInputUpdated(bus_id, port));
    }

    /// Set where a bus input's meter (and analyzer) taps its signal.
    pub(crate) fn set_bus_input_meter_insertion(
        &self,
        bus_id: BusId,
        port: PortId,
        meter: Insertion,
    ) {
        self.update_bus_input(bus_id, port, |l| l.meter_insertion = meter);
    }

    /// Set where a bus input reads the source signal, relative to the source
    /// fader.
    pub(crate) fn set_bus_input_insertion(
        &self,
        bus_id: BusId,
        port: PortId,
        insertion: Insertion,
    ) {
        self.update_bus_input(bus_id, port, |l| l.insertion = insertion);
    }

    /// Set which source channels feed which channels of the bus.
    ///
    /// **A send crosses the signals**, and that is deliberate: a bus is
    /// livemix's own summing point rather than a wire with a negotiated format,
    /// so it holds samples and events side by side and takes whichever a source
    /// gives it. What each end is *configured* to carry only says how many
    /// endpoints there are to map between; it does not say what either end will
    /// refuse. So both ends are counted the same way - the audio channels, or
    /// the single endpoint messages alone leave where there are none - and a bus
    /// of notes has the one endpoint a port of notes has.
    ///
    /// **It is a floor and not a sum.** A [`ChannelMap`] describes the audio
    /// fold and nothing else, so adding the message endpoint to the count would
    /// read a mono channel as two and fold it into a stereo bus one channel at a
    /// time, leaving the other side of the mix silent.
    pub(crate) fn set_bus_input_channels(&self, bus_id: BusId, port: PortId, channels: ChannelMap) {
        let from = self
            .inner
            .ports
            .lock()
            .get(&port)
            .map_or(1, |p| p.kind.channels().max(usize::from(p.midi_enabled)));

        let to = self
            .inner
            .buses
            .lock()
            .get(&bus_id)
            .map_or(1, |b| b.kind.channels().max(usize::from(b.midi_enabled)));

        self.update_bus_input(bus_id, port, |l| {
            l.channels = channels;
            l.enabled = !channels.resolve(from, to).is_empty(from, to);
        });
    }

    /// Set which bus channels feed which channels of a destination port.
    ///
    /// **A bus output crosses the signals too**, for the other half of the same
    /// reason: what a destination port takes from the bus is whichever halves of
    /// the bus that port is set up to take. Refusing here on what either end was
    /// configured as would let MIDI into a bus and never out of one, which is
    /// not anywhere.
    ///
    /// **A port that is not there is still refused.** `a12d8ec5` dropped the
    /// signal test and the existence test together, because `signals_agree`
    /// answered `None` for both; only the first was meant to go. A link naming a
    /// port that has been removed reaches `bus_output_links.to_port`, which is
    /// `REFERENCES ports (id)` under `PRAGMA foreign_keys = ON`, and the failed
    /// insert rolls back a whole batch behind a `?` in the main loop - so a
    /// stale browser could exit the daemon. `ports` is read and released before
    /// `buses` is taken, which is the documented order.
    pub(crate) fn set_bus_output_channels(
        &self,
        bus_id: BusId,
        port: PortId,
        channels: ChannelMap,
    ) {
        if !self.inner.ports.lock().contains_key(&port) {
            return;
        }

        {
            let mut buses = self.inner.buses.lock();

            let Some(bus) = buses.get_mut(&bus_id) else {
                return;
            };

            bus.outputs.insert(port, BusOutput { channels });
        }

        self.notify(ClientEvent::BusOutputUpdated(bus_id, port));
    }

    /// Set the taps a bus's meters read.
    pub(crate) fn set_bus_meter_taps(&self, bus_id: BusId, meter: MeterTaps) {
        let mut buses = self.inner.buses.lock();

        let Some(bus) = buses.get_mut(&bus_id) else {
            return;
        };

        if bus.meter_taps == meter {
            return;
        }

        bus.meter_taps = meter;
        drop(buses);
        self.notify(ClientEvent::BusUpdated(bus_id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shared::Shared;

    /// Every bus this desk did not come up with.
    fn added(state: &SharedState<'_>, before: &[BusId]) -> BusId {
        let buses = state.buses().lock();

        let mut new = buses
            .keys()
            .filter(|id| !before.contains(id))
            .copied()
            .collect::<Vec<_>>();

        assert_eq!(new.len(), 1, "expected exactly one added bus");
        new.pop().unwrap()
    }

    /// **A send counts both ends the same way.** A bus of notes has no audio
    /// layout, so the endpoint a send maps into is the one its MIDI flag adds -
    /// counting only its audio channels would leave every send into it mapping
    /// nothing, and every such send disabled the moment it was made.
    #[test]
    fn a_send_into_a_bus_of_notes_maps_its_one_endpoint() {
        let shared = Shared::from_config(
            &crate::config::Config::new(),
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let state = shared.shared();

        let keys = state.add_port(Direction::Input, Kind::None, true);

        let before = state.buses().lock().keys().copied().collect::<Vec<_>>();
        state.add_bus(Kind::None, true);
        let bus_id = added(&state, &before);

        state.set_bus_input_channels(bus_id, keys, ChannelMap::AUTO);

        let buses = state.buses().lock();
        let bus = &buses[&bus_id];

        assert_eq!(bus.kind, Kind::None);
        assert!(bus.midi_enabled);
        assert_eq!(
            bus.carries,
            Carries {
                audio: false,
                events: true
            }
        );

        let send = bus
            .inputs
            .get(&keys)
            .expect("a send into a bus of notes was not stored");

        assert!(send.enabled, "a send into a bus of notes mapped nothing");
    }

    /// **A bus answers the two questions a port answers, and neither answer
    /// forces the other.** It can be made carrying both, and it can be left
    /// carrying nothing - which is allowed rather than refused, so the strip
    /// greys and stays there to have one of the two switched back on.
    #[test]
    fn a_bus_holds_a_layout_and_a_midi_flag_independently() {
        let shared = Shared::from_config(
            &crate::config::Config::new(),
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let state = shared.shared();

        let before = state.buses().lock().keys().copied().collect::<Vec<_>>();
        state.add_bus(Kind::Stereo, true);
        let bus_id = added(&state, &before);

        {
            let buses = state.buses().lock();
            let bus = &buses[&bus_id];

            assert_eq!(bus.kind, Kind::Stereo);
            assert!(bus.midi_enabled);
            assert_eq!(
                Carries::configured(bus.kind, bus.midi_enabled),
                Carries {
                    audio: true,
                    events: true
                }
            );
        }

        state.set_bus_config(bus_id, ConfigField::MidiEnabled.key(), Value::from(false));
        state.set_bus_kind(bus_id, Kind::None);

        let buses = state.buses().lock();
        let bus = &buses[&bus_id];

        assert_eq!(bus.kind, Kind::None);
        assert!(!bus.midi_enabled);
        assert!(
            Carries::configured(bus.kind, bus.midi_enabled).is_empty(),
            "a bus told to carry nothing was not left carrying nothing"
        );
    }
}
