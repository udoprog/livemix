use super::super::*;

/// One instantiated plugin in a chain.
#[derive(Debug, Clone)]
pub struct Plugin {
    pub(crate) id: PluginId,
    pub(crate) kind: PluginKind,
    pub(crate) insertion: Insertion,
    pub(crate) order: u32,
    pub(crate) enabled: bool,
    pub(crate) settings: BTreeMap<ConfigKey, Value>,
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
