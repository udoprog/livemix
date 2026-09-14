use super::super::*;

/// One saved way of looking at the mixer.
#[derive(Debug, Clone)]
pub struct Session {
    pub(crate) name: String,
    pub(crate) style: Style,
}

impl Session {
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
            _ => false,
        }
    }

    /// This session's configuration, as it would be stored.
    pub(crate) fn config(&self, field: ConfigField) -> Option<Value> {
        let value = match field {
            ConfigField::Name => self.name.clone(),
            ConfigField::Color | ConfigField::TextColor => self.style.config(field)?,
            _ => return None,
        };

        Some(Value::from(value))
    }
}

impl<'a> SharedState<'a> {
    /// Get the saved sessions.
    #[inline]
    pub(crate) fn sessions(&self) -> &Mutex<BTreeMap<SessionId, Session>> {
        &self.inner.sessions
    }

    /// Get the application-level JSON configuration of every session.
    #[inline]
    pub(crate) fn session_config(&self) -> &Mutex<BTreeMap<SessionId, BTreeMap<ConfigKey, Value>>> {
        &self.inner.session_config
    }

    /// Forget one of a session's application-level JSON settings.
    pub(crate) fn remove_session_setting(&self, session_id: SessionId, key: ConfigKey) {
        {
            let mut config = self.inner.session_config.lock();

            let Some(settings) = config.get_mut(&session_id) else {
                return;
            };

            if settings.remove(&key).is_none() {
                return;
            }
        }

        self.notify(ClientEvent::SessionSettingRemoved(session_id, key));
    }

    /// Create a session, and return what it was given as an identifier.
    pub(crate) fn add_session(&self) -> SessionId {
        let session_id = SessionId::random();

        {
            let mut sessions = self.inner.sessions.lock();

            let taken = sessions
                .values()
                .map(|s| s.name.as_str())
                .collect::<std::collections::HashSet<_>>();

            let name = next_name("session", &taken);

            sessions.insert(
                session_id,
                Session {
                    name,
                    style: Style::default(),
                },
            );
        }

        self.notify_created(ClientEvent::SessionUpdated(session_id));

        for field in ConfigField::SESSION {
            self.notify_created(ClientEvent::SessionConfigChanged(session_id, field.key()));
        }

        session_id
    }

    /// Store one of a session's configuration values: its name or a colour.
    pub(crate) fn set_session_config(
        &self,
        session_id: SessionId,
        key: ConfigKey,
        value: Value,
    ) -> Result<bool, api::SessionRefusal> {
        let Some(field) = ConfigField::from_key(&key) else {
            return Err(api::SessionRefusal::Invalid);
        };
        if !ConfigField::SESSION.contains(&field) {
            return Err(api::SessionRefusal::Invalid);
        }

        {
            let mut sessions = self.inner.sessions.lock();

            let Some(session) = sessions.get_mut(&session_id) else {
                return Err(api::SessionRefusal::Missing);
            };

            if !session.set_config(key, &value) {
                return Ok(false);
            }
        }

        self.notify(ClientEvent::SessionConfigChanged(session_id, key));
        Ok(true)
    }

    /// Remove a session and everything it was showing.
    pub(crate) fn remove_session(&self, session_id: SessionId) -> bool {
        if session_id.is_default() {
            return false;
        }

        let removed = self.inner.sessions.lock().remove(&session_id).is_some();

        if !removed {
            return false;
        }

        self.inner.session_config.lock().remove(&session_id);
        self.notify(ClientEvent::SessionRemoved(session_id));
        true
    }

    /// Store one of a session's application-level JSON settings.
    pub(crate) fn set_session_setting(&self, session_id: SessionId, key: ConfigKey, value: Value) {
        {
            if !self.inner.sessions.lock().contains_key(&session_id) {
                return;
            }

            let mut config = self.inner.session_config.lock();
            let settings = config.entry(session_id).or_default();

            if settings.get(&key) == Some(&value) {
                return;
            }

            settings.insert(key, value);
        }

        self.notify(ClientEvent::SessionSettingChanged(session_id, key));
    }

    /// Put one made thing — a mixer, a control surface — into a session, under
    /// an identifier that is free there.
    pub(crate) fn send_to_session(
        &self,
        session_id: SessionId,
        item: api::SessionItem,
        value: Value,
    ) -> Option<api::SessionItem> {
        if item.is_empty() {
            return None;
        }

        let landed = {
            if !self.inner.sessions.lock().contains_key(&session_id) {
                return None;
            }

            let config = self.inner.session_config.lock();
            let taken = config.get(&session_id);

            let mut landed = item;

            while taken.is_some_and(|settings| settings.contains_key(&landed.key())) {
                landed = landed.redrawn();
            }

            landed
        };

        self.set_session_setting(session_id, landed.key(), value);
        Some(landed)
    }

    /// How many clients are in each session, counting only those that have
    /// joined one: the audio backend and persistence never do.
    pub(crate) fn session_presence(&self) -> Vec<(SessionId, u32)> {
        let mut counts = BTreeMap::new();

        for inner in self.inner.live_clients() {
            let Some(session_id) = inner.session() else {
                continue;
            };

            *counts.entry(session_id).or_insert(0u32) += 1;
        }

        counts.into_iter().collect()
    }

    /// Tell every client that the population of the sessions has changed.
    #[inline]
    pub(crate) fn notify_session_presence(&self) {
        self.notify(ClientEvent::SessionPresenceChanged);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_actions_report_missing_invalid_unchanged_and_success() {
        let config = crate::config::Config::new();
        let storage = std::sync::Arc::new(crate::storage::Memory::new());
        let shared = crate::Shared::from_config(&config, storage).expect("a shared desk");
        let state = shared.shared();
        let missing = api::SessionId::new(999);

        assert_eq!(
            state.set_session_config(
                missing,
                ConfigField::Name.key(),
                Value::from(String::from("gone"))
            ),
            Err(api::SessionRefusal::Missing)
        );
        assert_eq!(
            state.set_session_config(
                api::SessionId::DEFAULT,
                ConfigField::Gain.key(),
                Value::from(String::from("invalid")),
            ),
            Err(api::SessionRefusal::Invalid)
        );

        let session = state.add_session();
        assert_eq!(
            state.set_session_config(
                session,
                ConfigField::Name.key(),
                Value::from(String::from("new"))
            ),
            Ok(true)
        );
        assert_eq!(
            state.set_session_config(
                session,
                ConfigField::Name.key(),
                Value::from(String::from("new"))
            ),
            Ok(false)
        );
        assert_eq!(
            state.send_to_session(
                missing,
                api::SessionItem::Mix {
                    id: api::MixId::new(1)
                },
                Value::from(String::from("x"))
            ),
            None
        );
        assert!(state.remove_session(missing) == false);
        assert!(state.remove_session(api::SessionId::DEFAULT) == false);
        assert!(state.remove_session(session));
    }
}
