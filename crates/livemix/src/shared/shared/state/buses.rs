use super::super::*;

/// Shared collection of buses.
pub struct SharedBuses<'a> {
    pub(crate) buses: MutexGuard<'a, HashMap<BusId, Bus>>,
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
    pub(crate) id: BusId,
    pub(crate) order: u32,
    pub(crate) name: String,
    pub(crate) style: Style,
    pub(crate) kind: Kind,
    pub(crate) signal: Signal,
    pub(crate) state: State,
    pub(crate) balance: f32,
    pub(crate) meter_insertion: Insertion,
    pub(crate) analyze: bool,
    pub(crate) desktop: bool,
    pub(crate) midi: MidiMeter,
    pub(crate) inputs: HashMap<PortId, BusInput>,
    pub(crate) outputs: HashMap<PortId, BusOutput>,
    pub(crate) record: bool,
    pub(crate) control: Arc<AtomicState>,
    pub(crate) balance_control: Arc<AtomicValue>,
    pub(crate) meter: Arc<AtomicMeter>,
    pub(crate) spectra: [Arc<AtomicSpectrum>; Insertion::TAPS],
}

impl Bus {
    #[inline]
    pub(crate) fn new(id: BusId, order: u32, name: String, kind: Kind, signal: Signal) -> Self {
        Self::from_state(
            id,
            order,
            name,
            kind,
            signal,
            Style::default(),
            State::default(),
            0.0,
            Insertion::PostFaderEffects,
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
            ConfigField::Name => match value.as_string() {
                Some(name) if name != self.name => {
                    self.name = name;
                    true
                }
                _ => false,
            },
            ConfigField::Color | ConfigField::TextColor => self.style.set_config(field, value),
            ConfigField::Desktop => set_flag(&mut self.desktop, value),
            ConfigField::Midi => set_midi(&mut self.midi, value),
            _ => false,
        }
    }

    /// This bus's configuration, as it would be stored.
    pub(crate) fn config(&self, field: ConfigField) -> Option<Value> {
        let value = match field {
            ConfigField::Name => self.name.clone(),
            ConfigField::Color | ConfigField::TextColor => self.style.config(field)?,
            ConfigField::Desktop => return flag_config(self.desktop),
            ConfigField::Midi => return Some(Value::from(self.midi.to_stored())),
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
        signal: Signal,
        style: Style,
        state: State,
        balance: f32,
        meter_insertion: Insertion,
        analyze: bool,
    ) -> Self {
        Self {
            id,
            order,
            name,
            style,
            kind,
            signal,
            state,
            balance,
            meter_insertion,
            analyze,
            desktop: false,
            midi: MidiMeter::Auto,
            record: false,
            inputs: HashMap::new(),
            outputs: HashMap::new(),
            control: AtomicState::shared(state),
            balance_control: AtomicValue::shared(balance),
            meter: AtomicMeter::shared(MeterLevels::default()),
            spectra: std::array::from_fn(|_| AtomicSpectrum::shared()),
        }
    }
}
