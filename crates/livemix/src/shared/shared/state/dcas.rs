use super::super::*;

/// A DCA: a fader that carries no signal, only the strips assigned to it.
pub struct Dca {
    pub(crate) id: DcaId,
    pub(crate) order: u32,
    pub(crate) name: String,
    pub(crate) style: Style,
    pub(crate) state: State,
    pub(crate) desktop: bool,
    pub(crate) targets: BTreeSet<DcaTarget>,
    pub(crate) control: Arc<AtomicState>,
}

impl Dca {
    #[inline]
    pub(crate) fn new(id: DcaId, order: u32, name: String) -> Self {
        Self::from_state(
            id,
            order,
            name,
            Style::seeded(id.get()),
            State::default(),
            BTreeSet::new(),
        )
    }

    pub(crate) fn from_state(
        id: DcaId,
        order: u32,
        name: String,
        style: Style,
        state: State,
        targets: BTreeSet<DcaTarget>,
    ) -> Self {
        Self {
            id,
            order,
            name,
            style,
            state,
            desktop: false,
            targets,
            control: AtomicState::shared(state),
        }
    }

    /// Store one configuration value, reporting whether it changed anything.
    /// See [`Bus::set_config`].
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
            _ => false,
        }
    }

    /// This DCA's configuration, as it would be stored.
    pub(crate) fn config(&self, field: ConfigField) -> Option<Value> {
        let value = match field {
            ConfigField::Name => self.name.clone(),
            ConfigField::Color | ConfigField::TextColor => self.style.config(field)?,
            ConfigField::Desktop => return flag_config(self.desktop),
            _ => return None,
        };

        Some(Value::from(value))
    }
}
