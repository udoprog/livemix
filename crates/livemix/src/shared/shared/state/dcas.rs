use super::super::*;

/// A DCA: a fader that carries no signal, only the strips assigned to it.
pub struct Dca {
    pub(crate) id: DcaId,
    pub(crate) order: u32,
    pub(crate) name: String,
    pub(crate) style: Style,
    pub(crate) state: State,
    pub(crate) desktop: bool,
    pub(crate) width: u32,
    pub(crate) layout: Option<Value>,
    pub(crate) targets: BTreeSet<DcaTarget>,
    pub(crate) control: Arc<AtomicState>,
}

impl Dca {
    #[inline]
    fn new(id: DcaId, order: u32, name: String) -> Self {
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
            width: api::STRIP_UNITS,
            layout: None,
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
            ConfigField::Name => match value.as_str().map(String::from) {
                Some(name) if name != self.name => {
                    self.name = name;
                    true
                }
                _ => false,
            },
            ConfigField::Color | ConfigField::TextColor => self.style.set_config(field, value),
            ConfigField::Desktop => set_flag(&mut self.desktop, value),
            ConfigField::Width => set_units(&mut self.width, value),
            ConfigField::StripLayout => set_layout(&mut self.layout, value),
            _ => false,
        }
    }

    /// Forget one stored value, as [`Port::remove_config`] does.
    ///
    /// [`Port::remove_config`]: super::Port::remove_config
    pub(crate) fn remove_config(&mut self, key: ConfigKey) -> bool {
        ConfigField::from_key(&key)
            .is_some_and(|field| forget_style(&mut self.style, &mut self.layout, field))
    }

    /// This DCA's configuration, as it would be stored.
    pub(crate) fn config(&self, field: ConfigField) -> Option<Value> {
        let value = match field {
            ConfigField::Name => self.name.clone(),
            ConfigField::Color | ConfigField::TextColor => self.style.config(field)?,
            ConfigField::Desktop => return flag_config(self.desktop),
            ConfigField::Width => return units_config(self.width),
            ConfigField::StripLayout => return self.layout.clone(),
            _ => return None,
        };

        Some(Value::from(value))
    }
}

impl<'a> SharedState<'a> {
    /// Get DCAs.
    #[inline]
    pub(crate) fn dcas(&self) -> &Mutex<HashMap<DcaId, Dca>> {
        &self.inner.dcas
    }

    /// Collect the lock-free handle of every DCA riding `target` into `out`.
    pub(crate) fn dcas_riding(&self, target: DcaTarget, out: &mut Vec<Arc<AtomicState>>) {
        out.clear();

        let dcas = self.inner.dcas.lock();

        let mut riding = dcas
            .values()
            .filter(|d| d.targets.contains(&target))
            .map(|d| (d.id, &d.control))
            .collect::<Vec<_>>();

        riding.sort_unstable_by_key(|&(id, _)| id);
        out.extend(riding.into_iter().map(|(_, control)| control.clone()));
    }

    /// Add a DCA, named after the lowest number not already spoken for.
    pub(crate) fn add_dca(&self) {
        let mut dcas = self.inner.dcas.lock();

        let taken = dcas
            .values()
            .map(|d| d.name.as_str())
            .collect::<std::collections::HashSet<_>>();

        let name = next_name("dca", &taken);

        let dca_id = DcaId::random();
        let order = dcas.len() as u32;
        dcas.insert(dca_id, Dca::new(dca_id, order, name));

        drop(dcas);

        self.notify_created(ClientEvent::DcaUpdated(dca_id));

        for field in ConfigField::DCA {
            self.notify_created(ClientEvent::DcaConfigChanged(dca_id, field.key()));
        }
    }

    /// Store one of a DCA's configuration values.
    pub(crate) fn set_dca_config(&self, dca_id: DcaId, key: ConfigKey, value: Value) {
        {
            let mut dcas = self.inner.dcas.lock();

            let Some(dca) = dcas.get_mut(&dca_id) else {
                return;
            };

            if !dca.set_config(key, &value) {
                return;
            }
        }

        self.notify(ClientEvent::DcaConfigChanged(dca_id, key));
    }

    /// Take one of a DCA's configuration values off the desk and off disk. See
    /// [`SharedState::remove_port_config`].
    pub(crate) fn remove_dca_config(&self, dca_id: DcaId, key: ConfigKey) {
        {
            let mut dcas = self.inner.dcas.lock();

            let Some(dca) = dcas.get_mut(&dca_id) else {
                return;
            };

            if !dca.remove_config(key) {
                return;
            }
        }

        self.notify(ClientEvent::DcaConfigRemoved(dca_id, key));
    }

    /// Remove the given DCA.
    pub(crate) fn remove_dca(&self, dca_id: DcaId) {
        let mut dcas = self.inner.dcas.lock();

        if dcas.remove(&dca_id).is_some() {
            drop(dcas);
            self.notify(ClientEvent::DcaRemoved(dca_id));
        }
    }

    /// Reorder the given DCA.
    pub(crate) fn reorder_dca(&self, dca_id: DcaId, delta: i32) {
        let Ok(delta) = isize::try_from(delta) else {
            return;
        };

        let mut dcas = self.inner.dcas.lock();

        let mut sort = dcas.values().map(|d| (d.order, d.id)).collect::<Vec<_>>();
        sort.sort();

        let Some((current, new)) = sort
            .iter()
            .position(|(_, id)| *id == dca_id)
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
                && let Some(d) = dcas.get_mut(&id)
            {
                d.order = new_order;
                changed = true;
            }
        }

        if changed {
            self.notify(ClientEvent::DcasReordered);
        }
    }

    /// Put a strip under a DCA, or take it back out.
    pub(crate) fn assign_dca(&self, dca_id: DcaId, target: DcaTarget, assigned: bool) {
        {
            let mut dcas = self.inner.dcas.lock();

            let Some(dca) = dcas.get_mut(&dca_id) else {
                return;
            };

            let changed = if assigned {
                dca.targets.insert(target)
            } else {
                dca.targets.remove(&target)
            };

            if !changed {
                return;
            }
        }

        self.notify(ClientEvent::DcaAssigned(dca_id, target, assigned));
    }

    /// Drop every DCA assignment naming a strip that has gone.
    pub(crate) fn drop_dca_assignments(&self, target: DcaTarget) {
        let mut dcas = self.inner.dcas.lock();

        for dca in dcas.values_mut() {
            dca.targets.remove(&target);
        }
    }
}
