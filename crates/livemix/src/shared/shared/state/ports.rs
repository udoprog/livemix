use super::super::*;

/// Shared access to input and output ports.
pub struct SharedPorts<'a> {
    pub(crate) ports: MutexGuard<'a, HashMap<PortId, Port>>,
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
    pub(crate) direction: Direction,
    pub(crate) id: PortId,
    pub(crate) order: u32,
    pub(crate) name: String,
    pub(crate) channel: Channel,
    pub(crate) kind: Kind,
    pub(crate) signal: Signal,
    pub(crate) style: Style,
    pub(crate) state: State,
    pub(crate) trim: f32,
    pub(crate) polarity: Polarity,
    pub(crate) balance: f32,
    pub(crate) analyze: bool,
    pub(crate) meter_insertion: Insertion,
    pub(crate) monitor: bool,
    pub(crate) desktop: bool,
    pub(crate) device: bool,
    pub(crate) midi: MidiMeter,
    pub(crate) outputs: HashMap<PortId, PortOutput>,
    pub(crate) record: bool,
    pub(crate) control: Arc<AtomicState>,
    pub(crate) trim_control: Arc<AtomicValue>,
    pub(crate) polarity_control: Arc<AtomicPolarity>,
    pub(crate) balance_control: Arc<AtomicValue>,
    pub(crate) meter: Arc<AtomicMeter>,
    pub(crate) spectra: [Arc<AtomicSpectrum>; Insertion::TAPS],
}

impl Port {
    #[inline]
    pub(crate) fn new(
        direction: Direction,
        id: PortId,
        order: u32,
        name: String,
        channel: Channel,
        kind: Kind,
        signal: Signal,
        style: Style,
    ) -> Self {
        Self::from_state(
            direction,
            id,
            order,
            name,
            channel,
            kind,
            signal,
            style,
            State::default(),
            1.0,
            Polarity::FLAT,
            0.0,
            false,
            Insertion::PostFaderEffects,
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
        signal: Signal,
        style: Style,
        state: State,
        trim: f32,
        polarity: Polarity,
        balance: f32,
        analyze: bool,
        meter_insertion: Insertion,
        monitor: bool,
    ) -> Self {
        Self {
            direction,
            id,
            order,
            name,
            channel,
            kind,
            signal,
            style,
            analyze,
            meter_insertion,
            monitor,
            desktop: false,
            device: false,
            midi: MidiMeter::Auto,
            outputs: HashMap::new(),
            record: false,
            control: AtomicState::shared(state),
            trim_control: AtomicValue::shared(trim),
            polarity_control: AtomicPolarity::shared(polarity),
            balance_control: AtomicValue::shared(balance),
            meter: AtomicMeter::shared(MeterLevels::default()),
            spectra: std::array::from_fn(|_| AtomicSpectrum::shared()),
            state,
            trim,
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
            ConfigField::Name => match value.as_string() {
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
            ConfigField::Device if self.signal.is_midi() => false,
            ConfigField::Device => set_flag(&mut self.device, value),
            ConfigField::Midi => set_midi(&mut self.midi, value),
            _ => false,
        }
    }

    /// This port's configuration, as it would be stored.
    pub(crate) fn config(&self, field: ConfigField) -> Option<Value> {
        let value = match field {
            ConfigField::Name => self.name.clone(),
            ConfigField::Channel => self.channel.as_prop_value().into_owned(),
            ConfigField::Color | ConfigField::TextColor => self.style.config(field)?,
            ConfigField::Desktop => return flag_config(self.desktop),
            ConfigField::Device => return flag_config(self.device),
            ConfigField::Midi => return Some(Value::from(self.midi.to_stored())),
            _ => return None,
        };

        Some(Value::from(value))
    }
}
