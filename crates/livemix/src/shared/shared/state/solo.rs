use super::super::*;

impl<'a> SharedState<'a> {
    /// How soloing listens.
    #[inline]
    pub(crate) fn solo_config(&self) -> api::SoloConfig {
        *self.inner.solo_config.lock()
    }

    /// Exempt a strip from an in-place solo, or stop exempting it.
    pub(crate) fn set_solo_safe(&self, target: ControlTarget, solo_safe: bool) {
        /// Write the switch and the mirror it is read through, answering
        /// whether anything actually moved: restating a strip's existing
        /// setting must broadcast nothing and write nothing.
        fn apply(state: &mut State, control: &AtomicState, solo_safe: bool) -> bool {
            if state.solo_safe == solo_safe {
                return false;
            }

            state.solo_safe = solo_safe;
            control.store(*state);
            true
        }

        {
            let mut ports = self.inner.ports.lock();
            let mut buses = self.inner.buses.lock();
            let mut dcas = self.inner.dcas.lock();

            let changed = match target {
                ControlTarget::Port { id } => ports
                    .get_mut(&id)
                    .is_some_and(|p| apply(&mut p.state, &p.control, solo_safe)),
                ControlTarget::BusInput { bus: id, port } => buses
                    .get_mut(&id)
                    .and_then(|b| b.inputs.get_mut(&port))
                    .is_some_and(|i| apply(&mut i.state, &i.control, solo_safe)),
                ControlTarget::Bus { id } => buses
                    .get_mut(&id)
                    .is_some_and(|b| apply(&mut b.state, &b.control, solo_safe)),
                ControlTarget::Dca { id } => dcas
                    .get_mut(&id)
                    .is_some_and(|d| apply(&mut d.state, &d.control, solo_safe)),
            };

            if !changed {
                return;
            }
        }

        self.notify(match target {
            ControlTarget::Port { id } => ClientEvent::PortUpdated(id),
            ControlTarget::BusInput { bus, port } => ClientEvent::BusInputUpdated(bus, port),
            ControlTarget::Bus { id } => ClientEvent::BusUpdated(id),
            ControlTarget::Dca { id } => ClientEvent::DcaUpdated(id),
        });
    }
}
